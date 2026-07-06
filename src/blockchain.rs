//! The chain itself: block validation, the difficulty thermostat, minting,
//! and fork choice by cumulative difficulty.

use std::time::{SystemTime, UNIX_EPOCH};

use thiserror::Error;

use crate::block::{calculate_hash, calculate_hash_for_block, Block};
use crate::ledger::{
    apply_transaction, process_transactions, validate_standalone_transaction, LedgerState,
};
use crate::mempool::Mempool;
use crate::pos::{
    is_block_staking_valid, BLOCK_GENERATION_INTERVAL, DIFFICULTY_ADJUSTMENT_INTERVAL,
};
use crate::transaction::{
    get_balance, get_coinbase_transaction, get_transaction_fee, Asset, Transaction, TxError,
};

pub const GENESIS_TIMESTAMP: i64 = 1465154705;

/// The hard-coded anchor of trust. Every node must have this exact block, so
/// its fields (including the placeholder minter address) are constants.
pub fn genesis_block() -> Block {
    let hash = calculate_hash(0, "", GENESIS_TIMESTAMP, &[], 1, 0, "genesis");
    Block {
        index: 0,
        hash,
        previous_hash: String::new(),
        timestamp: GENESIS_TIMESTAMP,
        data: vec![],
        difficulty: 1,
        minter_balance: 0,
        minter_address: "genesis".into(),
    }
}

pub fn get_current_timestamp() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock is after 1970")
        .as_secs() as i64
}

#[derive(Error, Debug, Clone, PartialEq)]
pub enum BlockError {
    #[error("invalid index: expected {expected}, got {got}")]
    BadIndex { expected: u64, got: u64 },
    #[error("invalid previousHash: block does not extend the real parent")]
    BadPreviousHash,
    #[error("invalid timestamp: outside the allowed window")]
    BadTimestamp,
    #[error("invalid hash: contents do not hash to the claimed value")]
    BadHash,
    #[error("invalid minterBalance: does not match the ledger")]
    BadMinterBalance,
    #[error("staking lottery ticket does not win")]
    StakeNotWinning,
    #[error("invalid transactions: {0}")]
    Tx(#[from] TxError),
    #[error("genesis block does not match")]
    BadGenesis,
    #[error("received chain does not have more cumulative difficulty")]
    NotHeavier,
}

pub fn is_valid_new_block(
    new_block: &Block,
    previous_block: &Block,
    state: &LedgerState,
) -> Result<(), BlockError> {
    if new_block.index != previous_block.index + 1 {
        return Err(BlockError::BadIndex {
            expected: previous_block.index + 1,
            got: new_block.index,
        });
    }
    if new_block.previous_hash != previous_block.hash {
        return Err(BlockError::BadPreviousHash);
    }
    // Timestamps feed the staking lottery, so bound them: at most 60s in the
    // future, and no more than 60s before the parent (loose clock tolerance).
    if new_block.timestamp <= previous_block.timestamp - 60
        || new_block.timestamp >= get_current_timestamp() + 60
    {
        return Err(BlockError::BadTimestamp);
    }
    if calculate_hash_for_block(new_block) != new_block.hash {
        return Err(BlockError::BadHash);
    }
    // The minter cannot inflate their claimed stake: check it against the
    // ledger (staking weight is the COIN balance).
    if new_block.minter_address != "genesis"
        && get_balance(&new_block.minter_address, &state.unspent_tx_outs, Asset::Coin)
            != new_block.minter_balance
    {
        return Err(BlockError::BadMinterBalance);
    }
    if !is_block_staking_valid(
        &new_block.previous_hash,
        &new_block.minter_address,
        new_block.timestamp,
        new_block.minter_balance,
        new_block.difficulty,
    ) {
        return Err(BlockError::StakeNotWinning);
    }
    Ok(())
}

pub struct Blockchain {
    chain: Vec<Block>,
    state: LedgerState,
    /// Set when the chain changed and the host should persist the log.
    dirty: bool,
}

impl Default for Blockchain {
    fn default() -> Self {
        Self::new()
    }
}

impl Blockchain {
    pub fn new() -> Self {
        Blockchain {
            chain: vec![genesis_block()],
            state: LedgerState::default(),
            dirty: false,
        }
    }

    pub fn blocks(&self) -> &[Block] {
        &self.chain
    }

    pub fn latest_block(&self) -> &Block {
        self.chain.last().expect("the chain is never empty")
    }

    pub fn state(&self) -> &LedgerState {
        &self.state
    }

    /// Take the "needs saving" flag; the host persists when it sees true.
    /// (The TypeScript original used a callback; a flag keeps the consensus
    /// type free of host closures.)
    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    /// Difficulty rises when the last 10 blocks came faster than the 10s
    /// target, and falls when they came slower — keeping block production
    /// steady no matter how much stake is participating.
    pub fn get_difficulty(&self) -> u64 {
        let latest = self.latest_block();
        if !latest.index.is_multiple_of(DIFFICULTY_ADJUSTMENT_INTERVAL) || latest.index == 0 {
            return latest.difficulty;
        }
        let Some(previous_adjustment) = self
            .chain
            .len()
            .checked_sub(1 + DIFFICULTY_ADJUSTMENT_INTERVAL as usize)
            .and_then(|i| self.chain.get(i))
        else {
            return latest.difficulty;
        };
        let time_expected = BLOCK_GENERATION_INTERVAL * DIFFICULTY_ADJUSTMENT_INTERVAL as i64;
        let time_taken = latest.timestamp - previous_adjustment.timestamp;
        if time_taken < time_expected / 2 {
            previous_adjustment.difficulty * 2
        } else if time_taken > time_expected * 2 {
            (previous_adjustment.difficulty / 2).max(1)
        } else {
            previous_adjustment.difficulty
        }
    }

    /// The single front door: validate the block, validate and apply its
    /// transactions, then update the ledger and prune the pool.
    pub fn add_block(&mut self, new_block: Block, mempool: &mut Mempool) -> Result<(), BlockError> {
        is_valid_new_block(&new_block, self.latest_block(), &self.state)?;
        let updated_state = process_transactions(&new_block.data, &self.state, new_block.index)?;
        self.chain.push(new_block);
        self.state = updated_state;
        mempool.update(&self.state);
        self.dirty = true;
        Ok(())
    }

    /// One Proof-of-Stake lottery attempt for the current second. Returns the
    /// freshly minted block if our ticket won, None otherwise.
    pub fn attempt_to_mint_block(
        &mut self,
        minter_address: &str,
        mempool: &mut Mempool,
    ) -> Option<Block> {
        let previous_block = self.latest_block();
        let minter_balance = get_balance(minter_address, &self.state.unspent_tx_outs, Asset::Coin);
        let difficulty = self.get_difficulty();
        let timestamp = get_current_timestamp();

        if !is_block_staking_valid(
            &previous_block.hash,
            minter_address,
            timestamp,
            minter_balance,
            difficulty,
        ) {
            return None;
        }

        let index = previous_block.index + 1;
        let previous_hash = previous_block.hash.clone();
        // Build the block by applying pool transactions to a simulated state
        // in order, keeping only those that stay valid as prices/balances
        // move — so the block we mint is guaranteed to pass
        // process_transactions.
        let mut sim_state = self.state.clone();
        let mut included: Vec<Transaction> = Vec::new();
        let mut total_fees = 0u64;
        for tx in mempool.transactions() {
            if validate_standalone_transaction(tx, &sim_state).is_err() {
                continue;
            }
            total_fees += get_transaction_fee(tx, &sim_state.unspent_tx_outs);
            included.push(tx.clone());
            sim_state = apply_transaction(tx, &sim_state);
        }

        let mut data = vec![get_coinbase_transaction(minter_address, index, total_fees)];
        data.extend(included);
        let hash = calculate_hash(
            index,
            &previous_hash,
            timestamp,
            &data,
            difficulty,
            minter_balance,
            minter_address,
        );
        let new_block = Block {
            index,
            hash,
            previous_hash,
            timestamp,
            data,
            difficulty,
            minter_balance,
            minter_address: minter_address.to_owned(),
        };
        self.add_block(new_block.clone(), mempool)
            .expect("a locally minted block is always valid");
        Some(new_block)
    }

    /// Fork choice: the chain backed by the most accumulated difficulty wins —
    /// NOT the longest one. Length can be faked with easy blocks; total
    /// difficulty measures how much stake-weighted "work" a chain represents.
    pub fn replace_chain(
        &mut self,
        new_chain: Vec<Block>,
        mempool: &mut Mempool,
    ) -> Result<(), BlockError> {
        let rebuilt_state = validate_chain_and_build_state(&new_chain)?;
        if cumulative_difficulty(&new_chain) <= cumulative_difficulty(&self.chain) {
            return Err(BlockError::NotHeavier);
        }
        self.chain = new_chain;
        self.state = rebuilt_state;
        mempool.update(&self.state);
        self.dirty = true;
        Ok(())
    }

    /// Replace the chain from a trusted source (disk load), running the
    /// identical full validation. Used at startup; there is no "heavier
    /// chain" comparison because we are adopting our own persisted history,
    /// not a peer's.
    pub fn adopt_chain(
        &mut self,
        new_chain: Vec<Block>,
        mempool: &mut Mempool,
    ) -> Result<(), BlockError> {
        let rebuilt_state = validate_chain_and_build_state(&new_chain)?;
        self.chain = new_chain;
        self.state = rebuilt_state;
        mempool.update(&self.state);
        Ok(())
    }
}

/// Replay a chain from genesis, validating every block and every transaction,
/// rebuilding the full ledger state (UTXOs + AMM pool + LP shares + order
/// book) as we go.
fn validate_chain_and_build_state(chain: &[Block]) -> Result<LedgerState, BlockError> {
    let Some(first) = chain.first() else {
        return Err(BlockError::BadGenesis);
    };
    if *first != genesis_block() {
        return Err(BlockError::BadGenesis);
    }
    let mut state = LedgerState::default();
    for window in chain.windows(2) {
        let [previous, block] = window else { unreachable!() };
        is_valid_new_block(block, previous, &state)?;
        state = process_transactions(&block.data, &state, block.index)?;
    }
    Ok(state)
}

pub fn cumulative_difficulty(chain: &[Block]) -> u128 {
    chain.iter().map(|b| u128::from(b.difficulty)).sum()
}
