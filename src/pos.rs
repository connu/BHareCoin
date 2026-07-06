//! The Proof-of-Stake staking lottery and its timing constants.

use primitive_types::U512;

use crate::crypto::sha256_hex;

pub const BLOCK_GENERATION_INTERVAL: i64 = 10; // target seconds between blocks
pub const DIFFICULTY_ADJUSTMENT_INTERVAL: u64 = 10; // blocks between adjustments

/// The Proof-of-Stake lottery (NaivecoinStake style):
///
/// ```text
/// SHA256(previousHash + address + timestamp)  <=  2^256 * (balance + 1) / difficulty
/// ```
///
/// The left side is an unpredictable but deterministic number the staker
/// cannot grind (their only free variable is the timestamp, one try per
/// second). The right side — the target — grows with the staker's balance:
/// more coins, more winning tickets. The +1 is an educational bootstrap so a
/// coinless node can still occasionally mint (otherwise no coins could ever
/// enter circulation).
///
/// The arithmetic runs in 512-bit integers because `2^256 * balance` does not
/// fit in 256 bits — the TypeScript original leaned on JavaScript's arbitrary
/// precision BigInt; Rust makes the required width explicit.
pub fn is_block_staking_valid(
    previous_hash: &str,
    minter_address: &str,
    timestamp: i64,
    minter_balance: u64,
    difficulty: u64,
) -> bool {
    if difficulty < 1 {
        return false;
    }
    let target = (U512::one() << 256) * U512::from(minter_balance + 1) / U512::from(difficulty);
    let staking_hash_hex = sha256_hex(&format!("{previous_hash}{minter_address}{timestamp}"));
    let staking_hash =
        U512::from_big_endian(&hex::decode(staking_hash_hex).expect("sha256 output is hex"));
    staking_hash <= target
}
