//! The node: everything one running participant owns, behind one lock.
//!
//! Consensus logic stays in pure-ish library types (`Blockchain`, `Mempool`,
//! …); this struct is the mutable composition the async tasks (HTTP, p2p,
//! minting loop) share. Lock discipline: take the node lock, do synchronous
//! work, release — never hold it across an await. Network sends go through
//! sync unbounded channels, so that rule is easy to keep.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use crate::blockchain::Blockchain;
use crate::mempool::Mempool;
use crate::simulator::EconomySimulator;
use crate::storage::save_chain;
use crate::wallet::Wallet;

pub struct Node {
    pub blockchain: Blockchain,
    pub mempool: Mempool,
    pub wallet: Wallet,
    pub simulator: EconomySimulator,
    pub minting: bool,
    /// Where to persist the block log; None disables persistence.
    pub chain_file: Option<PathBuf>,
}

pub type SharedNode = Arc<Mutex<Node>>;

impl Node {
    /// Save the chain if it changed since the last save.
    pub fn persist_if_dirty(&mut self) {
        if self.blockchain.take_dirty() {
            if let Some(path) = &self.chain_file {
                save_chain(path, self.blockchain.blocks());
            }
        }
    }
}
