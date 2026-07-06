//! Persistence for the block log. The chain is the single source of truth —
//! all derived state (UTXO set, AMM pool, LP shares, order book) is rebuilt by
//! replaying it — so persistence only needs to save the blocks. We NEVER trust
//! the file: on load the chain is handed to the normal full-validation path,
//! exactly as if a peer had sent it. A corrupt or tampered file simply fails
//! to load and we start from genesis.

use std::fs;
use std::path::Path;

use crate::block::Block;

pub fn save_chain(path: &Path, blocks: &[Block]) {
    let write = || -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, serde_json::to_string(blocks)?)
    };
    if let Err(error) = write() {
        eprintln!("storage: failed to save chain: {error}");
    }
}

/// Returns the parsed blocks, or None if absent/unreadable/malformed — the
/// caller starts fresh from genesis. Deserialization is already a full
/// structural check (every field of every tx kind must typecheck).
pub fn load_chain(path: &Path) -> Option<Vec<Block>> {
    let raw = fs::read_to_string(path).ok()?;
    let blocks: Vec<Block> = serde_json::from_str(&raw).ok()?;
    (!blocks.is_empty()).then_some(blocks)
}
