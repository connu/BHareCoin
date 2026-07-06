//! AMM invariants and the swap lifecycle, ported from the TypeScript suite.

use rustchain::amm::{get_spot_price, get_swap_output, shares_for_deposit, Pool};
use rustchain::ledger::{apply_transaction, validate_standalone_transaction, LedgerState};
use rustchain::transaction::{Asset, TxKind, TxOut, UnspentTxOut};
use rustchain::wallet::Identity;

fn pool_1k() -> Pool {
    Pool { reserve_coin: 1000, reserve_token: 1000, total_shares: 1000 }
}

#[test]
fn get_swap_output_obeys_constant_product_and_charges_the_fee() {
    let pool = pool_1k();
    let out = get_swap_output(&pool, Asset::Coin, 100);
    // Without a fee, x*y=k gives 1000 - 1000000/1100 ≈ 90.9 → 90. Fee makes it slightly less.
    assert!(out > 0 && out < 91, "expected <91, got {out}");
    // After the swap, k must not shrink (the fee makes it grow).
    let k_before = 1000u128 * 1000;
    let k_after = (1000 + 100) as u128 * (1000 - out) as u128;
    assert!(k_after >= k_before, "constant product must not decrease");
}

#[test]
fn swap_output_is_monotonic_in_input_size() {
    let pool = pool_1k();
    assert!(get_swap_output(&pool, Asset::Coin, 200) > get_swap_output(&pool, Asset::Coin, 100));
}

#[test]
fn larger_trades_suffer_worse_price_slippage() {
    let pool = pool_1k();
    let small = get_swap_output(&pool, Asset::Coin, 10);
    let big = get_swap_output(&pool, Asset::Coin, 500);
    let price_small = small as f64 / 10.0;
    let price_big = big as f64 / 500.0;
    assert!(price_big < price_small, "big trade should get fewer tokens per coin");
}

#[test]
fn a_coin_token_coin_round_trip_loses_the_fee() {
    let pool = pool_1k();
    let token_out = get_swap_output(&pool, Asset::Coin, 100);
    let pool_after = Pool {
        reserve_coin: pool.reserve_coin + 100,
        reserve_token: pool.reserve_token - token_out,
        total_shares: pool.total_shares,
    };
    let coin_back = get_swap_output(&pool_after, Asset::Token, token_out);
    assert!(coin_back < 100, "round trip should lose fee: got {coin_back} back from 100");
}

#[test]
fn shares_for_deposit_first_provider_gets_sqrt_coin_token() {
    assert_eq!(shares_for_deposit(&Pool::default(), 400, 900), 600); // sqrt(360000)
}

#[test]
fn spot_price_is_reserve_coin_over_reserve_token() {
    let pool = Pool { reserve_coin: 300, reserve_token: 150, total_shares: 1 };
    assert_eq!(get_spot_price(&pool), 2.0);
}

#[test]
fn a_signed_swap_validates_and_applies_updating_pool_and_paying_out() {
    let trader = Identity::random();
    let state = LedgerState {
        unspent_tx_outs: vec![UnspentTxOut::new("u1", 0, &trader.address, 100, Asset::Coin)],
        pool: pool_1k(),
        ..LedgerState::default()
    };
    // Swap 50 COIN in; 50 change back; expect protocol TOKEN out.
    let expected_out = get_swap_output(&state.pool, Asset::Coin, 50);
    let swap = trader.build_tx(
        &[("u1", 0)],
        vec![TxOut::new(&trader.address, 50, Asset::Coin)],
        TxKind::Swap { asset_in: Asset::Coin, amount_in: 50, min_amount_out: 0 },
    );
    assert!(validate_standalone_transaction(&swap, &state).is_ok(), "swap should validate");
    let next = apply_transaction(&swap, &state);
    assert_eq!(next.pool.reserve_coin, 1050);
    assert_eq!(next.pool.reserve_token, 1000 - expected_out);
    let received = next
        .unspent_tx_outs
        .iter()
        .find(|u| u.asset_id == Asset::Token && u.address == trader.address)
        .expect("trader should receive the swap output");
    assert_eq!(received.amount, expected_out);
}

#[test]
fn a_swap_failing_its_slippage_minimum_is_rejected() {
    let trader = Identity::random();
    let state = LedgerState {
        unspent_tx_outs: vec![UnspentTxOut::new("u1", 0, &trader.address, 100, Asset::Coin)],
        pool: pool_1k(),
        ..LedgerState::default()
    };
    let swap = trader.build_tx(
        &[("u1", 0)],
        vec![TxOut::new(&trader.address, 50, Asset::Coin)],
        TxKind::Swap { asset_in: Asset::Coin, amount_in: 50, min_amount_out: 999_999 }, // impossible
    );
    assert!(validate_standalone_transaction(&swap, &state).is_err());
}
