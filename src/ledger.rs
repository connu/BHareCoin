//! The ledger: the complete protocol state and the single state-transition
//! function that advances it. State is the UTXO set PLUS the AMM pool, its LP
//! shares, AND the limit order book. Because a chain's state is a fold of this
//! function over the block log, this is also exactly what rebuilds state when
//! replaying a peer's chain or loading one from disk.
//!
//! Rust twist: the transition is a pure function `&LedgerState -> Result<LedgerState>`.
//! Failure can't half-mutate anything — the old state is untouched by
//! construction, not by discipline.

use serde::{Deserialize, Serialize};

use crate::amm::{
    apply_add_liquidity, apply_remove_liquidity, apply_swap, validate_add_liquidity,
    validate_remove_liquidity, validate_swap, AmmDelta, LpShares, Pool,
};
use crate::crypto::is_valid_address;
use crate::orderbook::{
    apply_cancel_order, apply_place_order, validate_cancel_order, validate_place_order, BookDelta,
    OrderBook,
};
use crate::transaction::{
    check_duplicate_tx_ins, get_authorised_sender, get_transaction_fee, get_transaction_id,
    sum_inputs, sum_outputs, validate_coinbase_transaction, validate_transfer, Asset, Transaction,
    TxError, TxKind, UnspentTxOut, TOKEN_MAX_SUPPLY,
};

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LedgerState {
    pub unspent_tx_outs: Vec<UnspentTxOut>,
    pub pool: Pool,
    pub lp_shares: LpShares,
    pub book: OrderBook,
}

/// Total TOKEN in existence = tokens sitting in wallets, plus tokens locked in
/// the pool, plus tokens escrowed in resting sell orders. Used to enforce the
/// fixed token cap on issuance.
pub fn get_token_supply(state: &LedgerState) -> u64 {
    state
        .unspent_tx_outs
        .iter()
        .filter(|u| u.asset_id == Asset::Token)
        .map(|u| u.amount)
        .sum::<u64>()
        + state.pool.reserve_token
        + state.book.token_escrow_total()
}

/// Issuance mints new TOKEN (up to a fixed cap), authenticated by a COIN input
/// that is returned to the sender untouched. The synthetic-world money
/// printer, but bounded and checkable by every node.
fn validate_issue(tx: &Transaction, state: &LedgerState) -> Result<(), TxError> {
    let sender = get_authorised_sender(tx, &state.unspent_tx_outs)?;
    for out in &tx.tx_outs {
        if out.address != sender {
            return Err(TxError::BadIssue("outputs must return to sender".into()));
        }
        if !is_valid_address(&out.address) || out.amount == 0 {
            return Err(TxError::BadAmount);
        }
    }
    let coin_in = sum_inputs(tx, &state.unspent_tx_outs, Asset::Coin);
    if coin_in == 0 || coin_in != sum_outputs(tx, Asset::Coin) {
        return Err(TxError::BadIssue("needs a COIN input returned unspent as change".into()));
    }
    if sum_inputs(tx, &state.unspent_tx_outs, Asset::Token) != 0 {
        return Err(TxError::BadIssue("must not consume TOKEN".into()));
    }
    let minted = sum_outputs(tx, Asset::Token);
    if minted == 0 {
        return Err(TxError::BadIssue("must mint a positive amount of TOKEN".into()));
    }
    if u128::from(get_token_supply(state)) + minted > u128::from(TOKEN_MAX_SUPPLY) {
        return Err(TxError::ExceedsTokenCap(TOKEN_MAX_SUPPLY));
    }
    Ok(())
}

/// Validate any single transaction against the current state, dispatching on
/// its kind. The id/signature check here is what binds parameters to the
/// signature — tampering with a swap's amountIn changes the id and breaks the
/// signature.
pub fn validate_standalone_transaction(
    tx: &Transaction,
    state: &LedgerState,
) -> Result<(), TxError> {
    if get_transaction_id(tx) != tx.id {
        return Err(TxError::IdMismatch);
    }
    match &tx.kind {
        TxKind::Transfer => validate_transfer(tx, &state.unspent_tx_outs),
        TxKind::Issue => validate_issue(tx, state),
        TxKind::Swap { .. } => validate_swap(tx, &state.unspent_tx_outs, &state.pool),
        TxKind::AddLiquidity { .. } => {
            validate_add_liquidity(tx, &state.unspent_tx_outs, &state.pool)
        }
        TxKind::RemoveLiquidity { .. } => {
            validate_remove_liquidity(tx, &state.unspent_tx_outs, &state.pool, &state.lp_shares)
        }
        TxKind::PlaceOrder { .. } => validate_place_order(tx, &state.unspent_tx_outs),
        TxKind::CancelOrder { .. } => {
            validate_cancel_order(tx, &state.unspent_tx_outs, &state.book)
        }
    }
}

/// Apply one already-validated transaction, returning the next state. Every
/// kind removes its consumed inputs and adds its signed outputs; typed kinds
/// also mutate the pool / LP shares / order book and may append
/// protocol-derived outputs.
pub fn apply_transaction(tx: &Transaction, state: &LedgerState) -> LedgerState {
    let consumed: Vec<(&str, u64)> = tx
        .tx_ins
        .iter()
        .filter(|tx_in| !tx_in.tx_out_id.is_empty())
        .map(|tx_in| (tx_in.tx_out_id.as_str(), tx_in.tx_out_index))
        .collect();
    let mut unspent_tx_outs: Vec<UnspentTxOut> = state
        .unspent_tx_outs
        .iter()
        .filter(|u| !consumed.contains(&(u.tx_out_id.as_str(), u.tx_out_index)))
        .cloned()
        .collect();
    unspent_tx_outs.extend(tx.tx_outs.iter().enumerate().map(|(index, out)| {
        UnspentTxOut::new(tx.id.clone(), index as u64, out.address.clone(), out.amount, out.asset_id)
    }));

    let mut pool = state.pool.clone();
    let mut lp_shares = state.lp_shares.clone();
    let mut book = state.book.clone();
    let mut extra_outputs = Vec::new();

    match &tx.kind {
        TxKind::Transfer | TxKind::Issue => {}
        TxKind::Swap { .. } => {
            let AmmDelta { pool: p, lp_shares: l, extra_outputs: e } =
                apply_swap(tx, &state.unspent_tx_outs, &state.pool, &state.lp_shares);
            (pool, lp_shares, extra_outputs) = (p, l, e);
        }
        TxKind::AddLiquidity { .. } => {
            let AmmDelta { pool: p, lp_shares: l, extra_outputs: e } =
                apply_add_liquidity(tx, &state.unspent_tx_outs, &state.pool, &state.lp_shares);
            (pool, lp_shares, extra_outputs) = (p, l, e);
        }
        TxKind::RemoveLiquidity { .. } => {
            let AmmDelta { pool: p, lp_shares: l, extra_outputs: e } =
                apply_remove_liquidity(tx, &state.unspent_tx_outs, &state.pool, &state.lp_shares);
            (pool, lp_shares, extra_outputs) = (p, l, e);
        }
        TxKind::PlaceOrder { .. } => {
            let BookDelta { book: b, extra_outputs: e } =
                apply_place_order(tx, &state.unspent_tx_outs, &state.book);
            (book, extra_outputs) = (b, e);
        }
        TxKind::CancelOrder { .. } => {
            let BookDelta { book: b, extra_outputs: e } = apply_cancel_order(tx, &state.book);
            (book, extra_outputs) = (b, e);
        }
    }

    unspent_tx_outs.extend(extra_outputs);
    LedgerState { unspent_tx_outs, pool, lp_shares, book }
}

/// The block-level state transition: validate every transaction against the
/// running state (applied in order, so trades see each other's price impact —
/// this ordering is where MEV would live), total the fees, check the coinbase,
/// and return the new state. Any error leaves the caller's state untouched.
pub fn process_transactions(
    transactions: &[Transaction],
    start_state: &LedgerState,
    block_index: u64,
) -> Result<LedgerState, TxError> {
    let Some((coinbase, rest)) = transactions.split_first() else {
        return Err(TxError::EmptyBlock);
    };
    check_duplicate_tx_ins(transactions)?;
    let mut state = start_state.clone();
    let mut total_fees = 0u64;
    for tx in rest {
        validate_standalone_transaction(tx, &state)?;
        total_fees += get_transaction_fee(tx, &state.unspent_tx_outs);
        state = apply_transaction(tx, &state);
    }
    validate_coinbase_transaction(coinbase, block_index, total_fees)?;
    Ok(apply_transaction(coinbase, &state))
}
