//! Ledger-level conservation rules, ported from the TypeScript suite.

use rustchain::economics::get_total_supply;
use rustchain::ledger::{get_token_supply, process_transactions, LedgerState};
use rustchain::monetary::get_cumulative_reward;
use rustchain::transaction::{
    get_coinbase_transaction, get_transaction_fee, validate_transfer, Asset, TxKind, TxOut,
    UnspentTxOut, TOKEN_MAX_SUPPLY,
};
use rustchain::wallet::Identity;

fn utxo(tx_out_id: &str, index: u64, address: &str, amount: u64, asset: Asset) -> UnspentTxOut {
    UnspentTxOut::new(tx_out_id, index, address, amount, asset)
}

#[test]
fn transfer_conserves_value_per_asset_and_computes_the_fee() {
    let a = Identity::random();
    let b = Identity::random();
    let utxos = vec![utxo("c1", 0, &a.address, 100, Asset::Coin)];
    let tx = a.build_tx(
        &[("c1", 0)],
        vec![
            TxOut::new(&b.address, 60, Asset::Coin),
            TxOut::new(&a.address, 30, Asset::Coin),
        ],
        TxKind::Transfer,
    );
    assert!(validate_transfer(&tx, &utxos).is_ok());
    assert_eq!(get_transaction_fee(&tx, &utxos), 10);
}

#[test]
fn a_transfer_that_creates_coins_is_rejected() {
    let a = Identity::random();
    let b = Identity::random();
    let utxos = vec![utxo("c1", 0, &a.address, 100, Asset::Coin)];
    let tx = a.build_tx(
        &[("c1", 0)],
        vec![TxOut::new(&b.address, 200, Asset::Coin)], // out > in
        TxKind::Transfer,
    );
    assert!(validate_transfer(&tx, &utxos).is_err());
}

#[test]
fn token_must_balance_exactly_no_token_fee_or_burn() {
    let a = Identity::random();
    let b = Identity::random();
    let utxos = vec![utxo("t1", 0, &a.address, 100, Asset::Token)];
    let burn = a.build_tx(
        &[("t1", 0)],
        vec![TxOut::new(&b.address, 90, Asset::Token)], // 10 TOKEN unaccounted
        TxKind::Transfer,
    );
    assert!(validate_transfer(&burn, &utxos).is_err());
}

#[test]
fn coinbase_pays_exactly_reward_plus_fees_and_supply_matches_the_schedule() {
    let minter = Identity::random();
    let coinbase = get_coinbase_transaction(&minter.address, 1, 0);
    let state = process_transactions(&[coinbase], &LedgerState::default(), 1)
        .expect("a lone valid coinbase is a valid block body");
    assert_eq!(get_total_supply(&state), 50);
    assert_eq!(get_total_supply(&state), get_cumulative_reward(1));
}

#[test]
fn a_block_with_a_wrong_coinbase_amount_is_rejected() {
    let minter = Identity::random();
    // Hand-craft a coinbase paying 999 instead of the 50 reward.
    let bad = minter.build_tx(
        &[("", 1)],
        vec![TxOut::new(&minter.address, 999, Asset::Coin)],
        TxKind::Transfer,
    );
    assert!(process_transactions(&[bad], &LedgerState::default(), 1).is_err());
}

#[test]
fn token_issuance_is_capped() {
    let a = Identity::random();
    let state = LedgerState {
        unspent_tx_outs: vec![utxo("c1", 0, &a.address, 10, Asset::Coin)],
        ..LedgerState::default()
    };
    let over_cap = a.build_tx(
        &[("c1", 0)],
        vec![
            TxOut::new(&a.address, 10, Asset::Coin),
            TxOut::new(&a.address, TOKEN_MAX_SUPPLY + 1, Asset::Token),
        ],
        TxKind::Issue,
    );
    let coinbase = get_coinbase_transaction(&a.address, 1, 0);
    assert!(process_transactions(&[coinbase, over_cap], &state, 1).is_err());
    assert_eq!(get_token_supply(&state), 0);
}
