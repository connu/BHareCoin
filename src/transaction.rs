//! The multi-asset UTXO transaction model.
//!
//! Where the TypeScript original carried a stringly-typed `kind` plus a loose
//! `params` bag, the Rust rebuild makes every transaction kind a variant of one
//! exhaustive enum carrying exactly its own parameters — malformed operations
//! are unrepresentable, and `match` forces every validator to handle every
//! kind. All amounts are integers (`u64`, summed in `u128`): consensus code
//! contains no floating point anywhere.

use std::collections::HashSet;
use std::fmt;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::crypto::{is_valid_address, sha256_hex, verify_signature};
use crate::monetary::get_block_reward;

/// The two assets in this economy. COIN is the native, staked, fee-paying
/// money; TOKEN is a second asset that trades against COIN on the AMM and the
/// limit order book.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Asset {
    #[serde(rename = "COIN")]
    Coin,
    #[serde(rename = "TOKEN")]
    Token,
}

impl Asset {
    pub const ALL: [Asset; 2] = [Asset::Coin, Asset::Token];

    pub fn other(self) -> Asset {
        match self {
            Asset::Coin => Asset::Token,
            Asset::Token => Asset::Coin,
        }
    }
}

impl fmt::Display for Asset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Asset::Coin => "COIN",
            Asset::Token => "TOKEN",
        })
    }
}

/// A capped, fixed token supply — no authority needed, every node can check it.
pub const TOKEN_MAX_SUPPLY: u64 = 1_000_000;

/// Order side for the on-chain limit order book (TOKEN priced in COIN).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Buy,
    Sell,
}

/// Transaction kinds. `Transfer` is an ordinary payment; the rest are typed
/// operations with their own validation and their own effect on ledger state —
/// the same idea that separates a plain send from a contract call on real
/// chains. Each variant carries its parameters, so "swap with a missing
/// amount" cannot even be constructed.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum TxKind {
    Transfer,
    Issue,
    Swap {
        asset_in: Asset,
        amount_in: u64,
        min_amount_out: u64,
    },
    AddLiquidity {
        amount_coin: u64,
        amount_token: u64,
    },
    RemoveLiquidity {
        shares: u64,
    },
    /// Rest an order on the on-chain book: buy locks COIN escrow, sell locks
    /// TOKEN escrow. `price_milli` is milli-COIN per TOKEN (integer, so
    /// consensus never touches a float).
    PlaceOrder {
        side: Side,
        price_milli: u64,
        amount: u64,
    },
    CancelOrder {
        order_id: String,
    },
}

/// A reference to a previous transaction output being spent, plus the
/// signature proving the spender owns the address that output paid.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TxIn {
    pub tx_out_id: String,
    pub tx_out_index: u64,
    pub signature: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TxOut {
    pub address: String,
    pub amount: u64,
    pub asset_id: Asset,
}

impl TxOut {
    pub fn new(address: impl Into<String>, amount: u64, asset_id: Asset) -> Self {
        TxOut { address: address.into(), amount, asset_id }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Transaction {
    pub id: String,
    pub tx_ins: Vec<TxIn>,
    pub tx_outs: Vec<TxOut>,
    pub kind: TxKind,
}

/// The ledger state: every output that has been created and not yet spent.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UnspentTxOut {
    pub tx_out_id: String,
    pub tx_out_index: u64,
    pub address: String,
    pub amount: u64,
    pub asset_id: Asset,
}

impl UnspentTxOut {
    pub fn new(
        tx_out_id: impl Into<String>,
        tx_out_index: u64,
        address: impl Into<String>,
        amount: u64,
        asset_id: Asset,
    ) -> Self {
        UnspentTxOut {
            tx_out_id: tx_out_id.into(),
            tx_out_index,
            address: address.into(),
            amount,
            asset_id,
        }
    }
}

/// Everything that can make a transaction invalid. The TypeScript original
/// logged a string and returned `false`; here rejection reasons are typed,
/// carried in `Result`s, and surfaced through the API.
#[derive(Error, Debug, Clone, PartialEq)]
pub enum TxError {
    #[error("transaction id does not match its contents")]
    IdMismatch,
    #[error("transaction must have at least one input and one output")]
    Empty,
    #[error("inputs are unauthorised, mixed-owner, or already spent")]
    Unauthorised,
    #[error("invalid address in output: {0}")]
    BadAddress(String),
    #[error("output amounts must be positive")]
    BadAmount,
    #[error("transaction creates {0}: in={1} out={2}")]
    CreatesAsset(Asset, u128, u128),
    #[error("transaction burns {0}: non-COIN assets must balance exactly (in={1} out={2})")]
    BurnsAsset(Asset, u128, u128),
    #[error("coinbase is malformed: {0}")]
    BadCoinbase(String),
    #[error("duplicate input spent twice in one block: {0}")]
    DuplicateTxIn(String),
    #[error("issue: {0}")]
    BadIssue(String),
    #[error("issuance would exceed the {0} TOKEN cap")]
    ExceedsTokenCap(u64),
    #[error("swap: {0}")]
    BadSwap(String),
    #[error("swap output {actual} is below the declared minimum {minimum} (slippage)")]
    Slippage { actual: u64, minimum: u64 },
    #[error("pool has no liquidity")]
    NoLiquidity,
    #[error("liquidity: {0}")]
    BadLiquidity(String),
    #[error("order: {0}")]
    BadOrder(String),
    #[error("order {0} does not exist on the book")]
    UnknownOrder(String),
    #[error("order {0} belongs to another address")]
    NotOrderOwner(String),
    #[error("block has no transactions")]
    EmptyBlock,
}

/// The transaction id commits to WHAT is spent, WHERE it goes, WHICH assets,
/// and (for typed txs) the operation and its parameters — but never the
/// signatures (they sign this id, so they can't be part of it:
/// chicken-and-egg).
pub fn get_transaction_id(tx: &Transaction) -> String {
    let tx_in_content: String = tx
        .tx_ins
        .iter()
        .map(|tx_in| format!("{}{}", tx_in.tx_out_id, tx_in.tx_out_index))
        .collect();
    let tx_out_content: String = tx
        .tx_outs
        .iter()
        .map(|tx_out| format!("{}{}{}", tx_out.address, tx_out.amount, tx_out.asset_id))
        .collect();
    let kind_content =
        serde_json::to_string(&tx.kind).expect("a TxKind always serializes");
    sha256_hex(&format!("{tx_in_content}{tx_out_content}{kind_content}"))
}

pub fn find_unspent_tx_out<'a>(
    tx_out_id: &str,
    tx_out_index: u64,
    unspent_tx_outs: &'a [UnspentTxOut],
) -> Option<&'a UnspentTxOut> {
    unspent_tx_outs
        .iter()
        .find(|u| u.tx_out_id == tx_out_id && u.tx_out_index == tx_out_index)
}

/// Balance of one asset held by an address.
pub fn get_balance(address: &str, unspent_tx_outs: &[UnspentTxOut], asset_id: Asset) -> u64 {
    unspent_tx_outs
        .iter()
        .filter(|u| u.address == address && u.asset_id == asset_id)
        .map(|u| u.amount)
        .sum()
}

/// The coinbase transaction creates new COIN as the minting reward. It has a
/// fake input (indexed by block height so each block's coinbase id is unique).
/// The minter also collects the total fees from every other tx in the block.
pub fn get_coinbase_transaction(
    minter_address: &str,
    block_index: u64,
    total_fees: u64,
) -> Transaction {
    let tx_ins = vec![TxIn {
        tx_out_id: String::new(),
        tx_out_index: block_index,
        signature: String::new(),
    }];
    let tx_outs = vec![TxOut::new(
        minter_address,
        get_block_reward(block_index) + total_fees,
        Asset::Coin,
    )];
    let mut tx = Transaction {
        id: String::new(),
        tx_ins,
        tx_outs,
        kind: TxKind::Transfer,
    };
    tx.id = get_transaction_id(&tx);
    tx
}

pub fn is_coinbase(tx: &Transaction) -> bool {
    tx.tx_ins.len() == 1 && tx.tx_ins[0].tx_out_id.is_empty()
}

/// Sum inputs / outputs of one asset (in u128 so hostile values can't
/// overflow). Used for per-asset conservation.
pub fn sum_inputs(tx: &Transaction, unspent_tx_outs: &[UnspentTxOut], asset_id: Asset) -> u128 {
    tx.tx_ins
        .iter()
        .filter_map(|tx_in| find_unspent_tx_out(&tx_in.tx_out_id, tx_in.tx_out_index, unspent_tx_outs))
        .filter(|u| u.asset_id == asset_id)
        .map(|u| u128::from(u.amount))
        .sum()
}

pub fn sum_outputs(tx: &Transaction, asset_id: Asset) -> u128 {
    tx.tx_outs
        .iter()
        .filter(|o| o.asset_id == asset_id)
        .map(|o| u128::from(o.amount))
        .sum()
}

/// Net amount of one asset the transaction pays into the protocol
/// (inputs − change), or None if outputs exceed inputs.
pub fn net_input(tx: &Transaction, unspent_tx_outs: &[UnspentTxOut], asset_id: Asset) -> Option<u64> {
    let paid_in = sum_inputs(tx, unspent_tx_outs, asset_id)
        .checked_sub(sum_outputs(tx, asset_id))?;
    u64::try_from(paid_in).ok()
}

/// Only ordinary transfers pay a fee (COIN in − COIN out). Typed txs move
/// value into/out of the protocol, which is not a fee, so they contribute
/// nothing.
pub fn get_transaction_fee(tx: &Transaction, unspent_tx_outs: &[UnspentTxOut]) -> u64 {
    if tx.kind != TxKind::Transfer {
        return 0;
    }
    net_input(tx, unspent_tx_outs, Asset::Coin).unwrap_or(0)
}

/// The address that authorises a transaction: the owner of its inputs. Every
/// input must reference an output paid to the SAME address, and each signature
/// must verify against that address over the transaction id.
pub fn get_authorised_sender(
    tx: &Transaction,
    unspent_tx_outs: &[UnspentTxOut],
) -> Result<String, TxError> {
    let mut sender: Option<&str> = None;
    for tx_in in &tx.tx_ins {
        let referenced = find_unspent_tx_out(&tx_in.tx_out_id, tx_in.tx_out_index, unspent_tx_outs)
            .ok_or(TxError::Unauthorised)?;
        match sender {
            None => sender = Some(&referenced.address),
            Some(existing) if existing != referenced.address => {
                return Err(TxError::Unauthorised)
            }
            _ => {}
        }
        if !verify_signature(&referenced.address, &tx.id, &tx_in.signature) {
            return Err(TxError::Unauthorised);
        }
    }
    sender.map(str::to_owned).ok_or(TxError::Unauthorised)
}

/// Shared check for typed transactions that only return change to the sender:
/// every signed output must pay the sender, in a valid amount.
pub fn require_outputs_are_sender_change(tx: &Transaction, sender: &str) -> Result<(), TxError> {
    for out in &tx.tx_outs {
        if out.address != sender {
            return Err(TxError::BadOrder(format!(
                "signed outputs must be change back to the sender, not {}",
                out.address
            )));
        }
        if out.amount == 0 {
            return Err(TxError::BadAmount);
        }
    }
    Ok(())
}

/// Validate an ordinary transfer: signatures authorise it, outputs are well
/// formed, and value is conserved PER ASSET — no asset may be created, and
/// only COIN may be left behind as a fee (tokens must balance exactly).
pub fn validate_transfer(
    tx: &Transaction,
    unspent_tx_outs: &[UnspentTxOut],
) -> Result<(), TxError> {
    if get_transaction_id(tx) != tx.id {
        return Err(TxError::IdMismatch);
    }
    if tx.tx_ins.is_empty() || tx.tx_outs.is_empty() {
        return Err(TxError::Empty);
    }
    get_authorised_sender(tx, unspent_tx_outs)?;
    for tx_out in &tx.tx_outs {
        if !is_valid_address(&tx_out.address) {
            return Err(TxError::BadAddress(tx_out.address.clone()));
        }
        if tx_out.amount == 0 {
            return Err(TxError::BadAmount);
        }
    }
    for asset_id in Asset::ALL {
        let total_in = sum_inputs(tx, unspent_tx_outs, asset_id);
        let total_out = sum_outputs(tx, asset_id);
        if total_out > total_in {
            return Err(TxError::CreatesAsset(asset_id, total_in, total_out));
        }
        // Non-COIN assets must balance exactly — you cannot "tip" the minter in TOKEN.
        if asset_id != Asset::Coin && total_out != total_in {
            return Err(TxError::BurnsAsset(asset_id, total_in, total_out));
        }
    }
    Ok(())
}

/// Validate the block's coinbase: exactly one COIN output paying reward + fees.
pub fn validate_coinbase_transaction(
    tx: &Transaction,
    block_index: u64,
    total_fees: u64,
) -> Result<(), TxError> {
    let bad = |msg: &str| Err(TxError::BadCoinbase(msg.to_owned()));
    if get_transaction_id(tx) != tx.id {
        return bad("id does not match contents");
    }
    let [tx_in] = tx.tx_ins.as_slice() else {
        return bad("must have exactly one txIn");
    };
    if tx_in.tx_out_index != block_index {
        return bad("txIn index must equal block height");
    }
    let [tx_out] = tx.tx_outs.as_slice() else {
        return bad("must have exactly one txOut");
    };
    if tx_out.asset_id != Asset::Coin {
        return bad("must pay COIN");
    }
    let expected = get_block_reward(block_index) + total_fees;
    if tx_out.amount != expected {
        return Err(TxError::BadCoinbase(format!(
            "must pay exactly reward+fees ({expected}), got {}",
            tx_out.amount
        )));
    }
    Ok(())
}

pub fn check_duplicate_tx_ins(transactions: &[Transaction]) -> Result<(), TxError> {
    let mut seen = HashSet::new();
    for tx in transactions {
        for tx_in in &tx.tx_ins {
            if tx_in.tx_out_id.is_empty() {
                continue; // coinbase fake input
            }
            let key = format!("{}:{}", tx_in.tx_out_id, tx_in.tx_out_index);
            if !seen.insert(key.clone()) {
                return Err(TxError::DuplicateTxIn(key));
            }
        }
    }
    Ok(())
}
