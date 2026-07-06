//! Proof-of-Stake lottery properties and chain persistence, ported from the
//! TypeScript suite.

use rustchain::block::Block;
use rustchain::pos::is_block_staking_valid;
use rustchain::storage::{load_chain, save_chain};

#[test]
fn staking_validity_is_deterministic() {
    let a = is_block_staking_valid("abc", "addr", 1000, 10, 5);
    let b = is_block_staking_valid("abc", "addr", 1000, 10, 5);
    assert_eq!(a, b);
}

#[test]
fn invalid_difficulty_never_wins() {
    assert!(!is_block_staking_valid("abc", "addr", 1000, 1_000_000, 0));
}

#[test]
fn more_stake_wins_more_often_proportional_lottery() {
    let difficulty = 50_000;
    let mut rich_wins = 0;
    let mut poor_wins = 0;
    for t in 0..3000 {
        if is_block_staking_valid("root", "rich", t, 1000, difficulty) {
            rich_wins += 1;
        }
        if is_block_staking_valid("root", "poor", t, 0, difficulty) {
            poor_wins += 1;
        }
    }
    assert!(rich_wins > poor_wins, "rich ({rich_wins}) should out-win poor ({poor_wins})");
}

#[test]
fn chain_save_load_is_a_faithful_round_trip() {
    let dir = std::env::temp_dir().join(format!("rustchain-test-{}", std::process::id()));
    let path = dir.join("chain.json");
    let block = |index: u64, hash: &str, previous: &str, timestamp: i64, minter: &str| Block {
        index,
        hash: hash.into(),
        previous_hash: previous.into(),
        timestamp,
        data: vec![],
        difficulty: 1,
        minter_balance: 0,
        minter_address: minter.into(),
    };
    let blocks = vec![
        block(0, "h0", "", 1465154705, "genesis"),
        block(1, "h1", "h0", 1465154715, "someminter"),
    ];
    save_chain(&path, &blocks);
    let loaded = load_chain(&path).expect("saved chain loads");
    assert_eq!(loaded, blocks);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn loading_a_missing_file_returns_none_start_fresh() {
    assert_eq!(load_chain(std::path::Path::new("/does/not/exist/chain.json")), None);
}
