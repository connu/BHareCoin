//! The automated market maker (AMM): a constant-product liquidity pool, the
//! same mechanism as Uniswap. There is no counterparty — you trade against a
//! pool of reserves, and the price is whatever keeps the product of the
//! reserves constant. Arbitrageurs keep that price honest. (The limit order
//! book in `orderbook.rs` is the discrete-counterparty alternative; the two
//! market structures coexist and arbitrage keeps them aligned.)
//!
//! Design note: a swap is cross-asset (COIN in, TOKEN out), so it cannot obey
//! the per-asset conservation rule ordinary transfers do — the pool absorbs
//! the difference. So AMM transactions are part-UTXO (their inputs and change
//! are signed like any tx) and part-account-model (the received amount and LP
//! shares are DERIVED by the protocol from pool state, not chosen by the
//! sender). Every node computes the same result, so consensus holds.
//!
//! All pool math is integer-only: intermediates run in `u128`, results floor
//! back to `u64` — bit-for-bit reproducible on every node.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::transaction::{
    get_authorised_sender, net_input, require_outputs_are_sender_change, sum_inputs, sum_outputs,
    Asset, Transaction, TxError, TxKind, UnspentTxOut,
};

pub const POOL_FEE_BPS: u128 = 30; // 0.3% fee, kept in the pool for liquidity providers

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Pool {
    pub reserve_coin: u64,
    pub reserve_token: u64,
    pub total_shares: u64,
}

/// LP shares by address. A BTreeMap so iteration (and serialization) order is
/// deterministic — consensus state must never depend on hash order.
pub type LpShares = BTreeMap<String, u64>;

/// Spot price = COIN per TOKEN = ratio of reserves. This is the "marginal"
/// price for an infinitely small trade; real trades move it (slippage).
/// Float is fine HERE because spot price is display/analytics only — it never
/// feeds consensus.
pub fn get_spot_price(pool: &Pool) -> f64 {
    if pool.reserve_token > 0 {
        pool.reserve_coin as f64 / pool.reserve_token as f64
    } else {
        0.0
    }
}

/// Constant-product output: `(x + Δx·(1−fee)) · (y − Δy) = x·y`, solved for Δy.
pub fn get_swap_output(pool: &Pool, asset_in: Asset, amount_in: u64) -> u64 {
    let (reserve_in, reserve_out) = match asset_in {
        Asset::Coin => (pool.reserve_coin, pool.reserve_token),
        Asset::Token => (pool.reserve_token, pool.reserve_coin),
    };
    if reserve_in == 0 || reserve_out == 0 || amount_in == 0 {
        return 0;
    }
    let amount_in_with_fee = u128::from(amount_in) * (10_000 - POOL_FEE_BPS);
    let out =
        amount_in_with_fee * u128::from(reserve_out) / (u128::from(reserve_in) * 10_000 + amount_in_with_fee);
    u64::try_from(out).expect("swap output is bounded by the reserve")
}

/// What a typed AMM transaction does to protocol state beyond the plain UTXO
/// updates: the new pool, the new LP share table, and any protocol-derived
/// outputs to append to the transaction.
pub struct AmmDelta {
    pub pool: Pool,
    pub lp_shares: LpShares,
    pub extra_outputs: Vec<UnspentTxOut>,
}

// ---- SWAP ----

pub fn validate_swap(
    tx: &Transaction,
    unspent_tx_outs: &[UnspentTxOut],
    pool: &Pool,
) -> Result<(), TxError> {
    let TxKind::Swap { asset_in, amount_in, min_amount_out } = tx.kind else {
        return Err(TxError::BadSwap("not a swap transaction".into()));
    };
    let sender = get_authorised_sender(tx, unspent_tx_outs)?;
    if amount_in == 0 {
        return Err(TxError::BadSwap("amountIn must be positive".into()));
    }
    let asset_out = asset_in.other();

    // Inputs must all be the input asset; signed outputs are only change of
    // that asset back to the sender (the received asset is appended by the
    // protocol).
    if sum_inputs(tx, unspent_tx_outs, asset_out) != 0 {
        return Err(TxError::BadSwap("inputs must be a single asset".into()));
    }
    if tx.tx_outs.iter().any(|o| o.asset_id != asset_in || o.address != sender) {
        return Err(TxError::BadSwap(
            "signed outputs must be sender change in the input asset".into(),
        ));
    }
    let paid_in = net_input(tx, unspent_tx_outs, asset_in);
    if paid_in != Some(amount_in) {
        return Err(TxError::BadSwap(format!(
            "net input does not match declared amountIn {amount_in}"
        )));
    }
    if pool.reserve_coin == 0 || pool.reserve_token == 0 {
        return Err(TxError::NoLiquidity);
    }
    let out = get_swap_output(pool, asset_in, amount_in);
    let reserve_out = match asset_out {
        Asset::Coin => pool.reserve_coin,
        Asset::Token => pool.reserve_token,
    };
    if out == 0 || out >= reserve_out {
        return Err(TxError::BadSwap("output not producible from reserves".into()));
    }
    if out < min_amount_out {
        return Err(TxError::Slippage { actual: out, minimum: min_amount_out });
    }
    Ok(())
}

pub fn apply_swap(
    tx: &Transaction,
    unspent_tx_outs: &[UnspentTxOut],
    pool: &Pool,
    lp_shares: &LpShares,
) -> AmmDelta {
    let sender = get_authorised_sender(tx, unspent_tx_outs).expect("swap was validated");
    let TxKind::Swap { asset_in, amount_in, .. } = tx.kind else {
        unreachable!("apply_swap is only called on swaps");
    };
    let asset_out = asset_in.other();
    let out = get_swap_output(pool, asset_in, amount_in);
    let new_pool = match asset_in {
        Asset::Coin => Pool {
            reserve_coin: pool.reserve_coin + amount_in,
            reserve_token: pool.reserve_token - out,
            total_shares: pool.total_shares,
        },
        Asset::Token => Pool {
            reserve_coin: pool.reserve_coin - out,
            reserve_token: pool.reserve_token + amount_in,
            total_shares: pool.total_shares,
        },
    };
    let extra_outputs = vec![UnspentTxOut::new(
        tx.id.clone(),
        tx.tx_outs.len() as u64,
        sender,
        out,
        asset_out,
    )];
    AmmDelta { pool: new_pool, lp_shares: lp_shares.clone(), extra_outputs }
}

// ---- ADD LIQUIDITY ----

/// Shares minted for a deposit. The first provider sets the price and gets
/// sqrt(coin·token) shares; later providers must match the pool ratio and get
/// shares proportional to the liquidity they add.
pub fn shares_for_deposit(pool: &Pool, amount_coin: u64, amount_token: u64) -> u64 {
    if pool.total_shares == 0 {
        (u128::from(amount_coin) * u128::from(amount_token)).isqrt() as u64
    } else {
        (u128::from(amount_token) * u128::from(pool.total_shares) / u128::from(pool.reserve_token))
            as u64
    }
}

pub fn validate_add_liquidity(
    tx: &Transaction,
    unspent_tx_outs: &[UnspentTxOut],
    pool: &Pool,
) -> Result<(), TxError> {
    let TxKind::AddLiquidity { amount_coin, amount_token } = tx.kind else {
        return Err(TxError::BadLiquidity("not an addLiquidity transaction".into()));
    };
    let sender = get_authorised_sender(tx, unspent_tx_outs)?;
    if amount_coin == 0 || amount_token == 0 {
        return Err(TxError::BadLiquidity("deposit amounts must be positive".into()));
    }
    require_outputs_are_sender_change(tx, &sender)
        .map_err(|_| TxError::BadLiquidity("signed outputs must be sender change".into()))?;
    let net_coin = net_input(tx, unspent_tx_outs, Asset::Coin);
    let net_token = net_input(tx, unspent_tx_outs, Asset::Token);
    if net_coin != Some(amount_coin) || net_token != Some(amount_token) {
        return Err(TxError::BadLiquidity(
            "net inputs do not match declared amounts".into(),
        ));
    }
    if pool.total_shares > 0 {
        let expected_coin = (u128::from(amount_token) * u128::from(pool.reserve_coin)
            / u128::from(pool.reserve_token)) as u64;
        if amount_coin != expected_coin {
            return Err(TxError::BadLiquidity(format!(
                "must match pool ratio (expected {expected_coin} COIN)"
            )));
        }
    }
    if shares_for_deposit(pool, amount_coin, amount_token) == 0 {
        return Err(TxError::BadLiquidity("deposit too small to mint any shares".into()));
    }
    Ok(())
}

pub fn apply_add_liquidity(
    tx: &Transaction,
    unspent_tx_outs: &[UnspentTxOut],
    pool: &Pool,
    lp_shares: &LpShares,
) -> AmmDelta {
    let sender = get_authorised_sender(tx, unspent_tx_outs).expect("addLiquidity was validated");
    let TxKind::AddLiquidity { amount_coin, amount_token } = tx.kind else {
        unreachable!("apply_add_liquidity is only called on addLiquidity");
    };
    let minted = shares_for_deposit(pool, amount_coin, amount_token);
    let new_pool = Pool {
        reserve_coin: pool.reserve_coin + amount_coin,
        reserve_token: pool.reserve_token + amount_token,
        total_shares: pool.total_shares + minted,
    };
    let mut new_shares = lp_shares.clone();
    *new_shares.entry(sender).or_insert(0) += minted;
    AmmDelta { pool: new_pool, lp_shares: new_shares, extra_outputs: vec![] }
}

// ---- REMOVE LIQUIDITY ----

pub fn validate_remove_liquidity(
    tx: &Transaction,
    unspent_tx_outs: &[UnspentTxOut],
    pool: &Pool,
    lp_shares: &LpShares,
) -> Result<(), TxError> {
    let TxKind::RemoveLiquidity { shares } = tx.kind else {
        return Err(TxError::BadLiquidity("not a removeLiquidity transaction".into()));
    };
    let sender = get_authorised_sender(tx, unspent_tx_outs)?;
    if shares == 0 {
        return Err(TxError::BadLiquidity("shares must be positive".into()));
    }
    if pool.total_shares == 0 {
        return Err(TxError::NoLiquidity);
    }
    if lp_shares.get(&sender).copied().unwrap_or(0) < shares {
        return Err(TxError::BadLiquidity("insufficient LP shares".into()));
    }
    // Authenticate with a COIN input that is returned to the sender in full —
    // the withdrawn COIN and TOKEN are appended by the protocol.
    let coin_in = sum_inputs(tx, unspent_tx_outs, Asset::Coin);
    if coin_in == 0 || coin_in != sum_outputs(tx, Asset::Coin) {
        return Err(TxError::BadLiquidity(
            "needs a COIN input returned unspent as change".into(),
        ));
    }
    if sum_inputs(tx, unspent_tx_outs, Asset::Token) != 0 || sum_outputs(tx, Asset::Token) != 0 {
        return Err(TxError::BadLiquidity("signed part must be COIN change only".into()));
    }
    if tx.tx_outs.iter().any(|o| o.address != sender) {
        return Err(TxError::BadLiquidity("change must return to sender".into()));
    }
    Ok(())
}

pub fn apply_remove_liquidity(
    tx: &Transaction,
    unspent_tx_outs: &[UnspentTxOut],
    pool: &Pool,
    lp_shares: &LpShares,
) -> AmmDelta {
    let sender =
        get_authorised_sender(tx, unspent_tx_outs).expect("removeLiquidity was validated");
    let TxKind::RemoveLiquidity { shares } = tx.kind else {
        unreachable!("apply_remove_liquidity is only called on removeLiquidity");
    };
    let coin_out = (u128::from(shares) * u128::from(pool.reserve_coin)
        / u128::from(pool.total_shares)) as u64;
    let token_out = (u128::from(shares) * u128::from(pool.reserve_token)
        / u128::from(pool.total_shares)) as u64;
    let new_pool = Pool {
        reserve_coin: pool.reserve_coin - coin_out,
        reserve_token: pool.reserve_token - token_out,
        total_shares: pool.total_shares - shares,
    };
    let mut new_shares = lp_shares.clone();
    if let Some(balance) = new_shares.get_mut(&sender) {
        *balance -= shares;
        if *balance == 0 {
            new_shares.remove(&sender);
        }
    }
    let mut extra_outputs = Vec::new();
    let mut index = tx.tx_outs.len() as u64;
    if coin_out > 0 {
        extra_outputs.push(UnspentTxOut::new(tx.id.clone(), index, sender.clone(), coin_out, Asset::Coin));
        index += 1;
    }
    if token_out > 0 {
        extra_outputs.push(UnspentTxOut::new(tx.id.clone(), index, sender, token_out, Asset::Token));
    }
    AmmDelta { pool: new_pool, lp_shares: new_shares, extra_outputs }
}
