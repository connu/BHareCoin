//! Block shape and hashing. Structure validation comes for free in Rust: a
//! peer's JSON either deserializes into `Block` (typed all the way down into
//! each transaction's kind and parameters) or it is rejected by serde — there
//! is no "shape check" pass like the TypeScript original needed.

use serde::{Deserialize, Serialize};

use crate::crypto::sha256_hex;
use crate::transaction::Transaction;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Block {
    pub index: u64,
    pub hash: String,
    pub previous_hash: String,
    /// Unix seconds. Signed, because timestamp arithmetic (clock-drift
    /// windows) subtracts.
    pub timestamp: i64,
    pub data: Vec<Transaction>,
    // Proof-of-Stake fields: who minted this block and under what conditions.
    pub difficulty: u64,
    pub minter_balance: u64,
    pub minter_address: String,
}

#[allow(clippy::too_many_arguments)]
pub fn calculate_hash(
    index: u64,
    previous_hash: &str,
    timestamp: i64,
    data: &[Transaction],
    difficulty: u64,
    minter_balance: u64,
    minter_address: &str,
) -> String {
    let data_json = serde_json::to_string(data).expect("transactions always serialize");
    sha256_hex(&format!(
        "{index}{previous_hash}{timestamp}{data_json}{difficulty}{minter_balance}{minter_address}"
    ))
}

pub fn calculate_hash_for_block(block: &Block) -> String {
    calculate_hash(
        block.index,
        &block.previous_hash,
        block.timestamp,
        &block.data,
        block.difficulty,
        block.minter_balance,
        &block.minter_address,
    )
}
