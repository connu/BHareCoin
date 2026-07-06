// rustchain — an educational Proof-of-Stake blockchain and synthetic
// macroeconomics laboratory, rebuilt in Rust from the naivechain-ts project.
//
// The library crate holds everything consensus-related plus the node's
// building blocks; src/main.rs wires them into a running node. Keeping the
// logic in a lib means the test suite exercises exactly the code the node runs.

pub mod amm;
pub mod block;
pub mod blockchain;
pub mod crypto;
pub mod economics;
pub mod http;
pub mod ledger;
pub mod mempool;
pub mod monetary;
pub mod node;
pub mod orderbook;
pub mod p2p;
pub mod pos;
pub mod simulator;
pub mod storage;
pub mod transaction;
pub mod wallet;
