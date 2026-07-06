//! Limit order book: escrow rules, deterministic matching, refunds, and the
//! conservation identity across the whole lifecycle.

use rustchain::economics::get_total_supply;
use rustchain::ledger::{
    apply_transaction, get_token_supply, validate_standalone_transaction, LedgerState,
};
use rustchain::orderbook::coin_escrow;
use rustchain::transaction::{Asset, Side, TxKind, TxOut, UnspentTxOut};
use rustchain::wallet::Identity;

fn utxo(id: &str, index: u64, address: &str, amount: u64, asset: Asset) -> UnspentTxOut {
    UnspentTxOut::new(id, index, address, amount, asset)
}

fn balance(state: &LedgerState, address: &str, asset: Asset) -> u64 {
    rustchain::transaction::get_balance(address, &state.unspent_tx_outs, asset)
}

/// Validate + apply, asserting per-asset conservation (wallets + pool + book
/// escrows) holds across the transition — the whole point of the design.
fn step(state: &LedgerState, tx: &rustchain::transaction::Transaction) -> LedgerState {
    validate_standalone_transaction(tx, state).expect("transaction should validate");
    let next = apply_transaction(tx, state);
    assert_eq!(get_total_supply(&next), get_total_supply(state), "COIN must be conserved");
    assert_eq!(get_token_supply(&next), get_token_supply(state), "TOKEN must be conserved");
    next
}

/// A buyer with COIN, a seller with TOKEN.
fn market() -> (Identity, Identity, LedgerState) {
    let buyer = Identity::random();
    let seller = Identity::random();
    let state = LedgerState {
        unspent_tx_outs: vec![
            utxo("fund-coin", 0, &buyer.address, 1000, Asset::Coin),
            utxo("fund-token", 0, &seller.address, 1000, Asset::Token),
            utxo("anchor", 0, &seller.address, 5, Asset::Coin), // seller's cancel anchor
        ],
        ..LedgerState::default()
    };
    (buyer, seller, state)
}

fn place_buy(who: &Identity, price_milli: u64, amount: u64, funding: (&str, u64), change: u64)
    -> rustchain::transaction::Transaction {
    let mut outs = Vec::new();
    if change > 0 {
        outs.push(TxOut::new(&who.address, change, Asset::Coin));
    }
    who.build_tx(&[funding], outs, TxKind::PlaceOrder { side: Side::Buy, price_milli, amount })
}

fn place_sell(who: &Identity, price_milli: u64, amount: u64, funding: (&str, u64), change: u64)
    -> rustchain::transaction::Transaction {
    let mut outs = Vec::new();
    if change > 0 {
        outs.push(TxOut::new(&who.address, change, Asset::Token));
    }
    who.build_tx(&[funding], outs, TxKind::PlaceOrder { side: Side::Sell, price_milli, amount })
}

#[test]
fn a_buy_order_escrows_exactly_the_ceiled_coin_value() {
    let (buyer, _, state) = market();
    // 50 TOKEN at 1.2 COIN → escrow ceil(50·1200/1000) = 60; change 940.
    let tx = place_buy(&buyer, 1200, 50, ("fund-coin", 0), 940);
    let next = step(&state, &tx);
    let bid = next.book.best_bid().expect("order rests on the book");
    assert_eq!((bid.remaining, bid.escrow), (50, 60));
    assert_eq!(next.book.coin_escrow_total(), 60);
    assert_eq!(balance(&next, &buyer.address, Asset::Coin), 940);
}

#[test]
fn a_buy_order_with_the_wrong_escrow_is_rejected() {
    let (buyer, _, state) = market();
    // Claims 50 TOKEN at 1.2 but only escrows 50 COIN (change 950) instead of 60.
    let tx = place_buy(&buyer, 1200, 50, ("fund-coin", 0), 950);
    assert!(validate_standalone_transaction(&tx, &state).is_err());
}

#[test]
fn a_sell_order_escrows_exactly_the_token_amount() {
    let (_, seller, state) = market();
    let tx = place_sell(&seller, 1500, 30, ("fund-token", 0), 970);
    let next = step(&state, &tx);
    let ask = next.book.best_ask().expect("order rests on the book");
    assert_eq!((ask.remaining, ask.escrow), (30, 30));
    assert_eq!(next.book.token_escrow_total(), 30);
}

#[test]
fn a_crossing_buy_fills_at_the_makers_price_and_refunds_the_improvement() {
    let (buyer, seller, state) = market();
    // Maker: sell 30 TOKEN at 1.0.
    let state = step(&state, &place_sell(&seller, 1000, 30, ("fund-token", 0), 970));
    // Taker: buy 30 TOKEN, willing to pay 1.2 (escrows 36).
    let buy = place_buy(&buyer, 1200, 30, ("fund-coin", 0), 964);
    let next = step(&state, &buy);
    // Fully matched: nothing rests.
    assert!(next.book.bids.is_empty() && next.book.asks.is_empty());
    // Buyer got 30 TOKEN and paid the MAKER's price (30 COIN), so 6 of the 36
    // escrow came back: 964 change + 6 refund.
    assert_eq!(balance(&next, &buyer.address, Asset::Token), 30);
    assert_eq!(balance(&next, &buyer.address, Asset::Coin), 970);
    // Seller received 30 COIN (plus their 5-coin anchor holding).
    assert_eq!(balance(&next, &seller.address, Asset::Coin), 35);
}

#[test]
fn a_partial_fill_rests_the_remainder_at_the_limit() {
    let (buyer, seller, state) = market();
    let state = step(&state, &place_sell(&seller, 1000, 30, ("fund-token", 0), 970));
    // Buy 50 at 1.0: 30 fill, 20 rest.
    let buy = place_buy(&buyer, 1000, 50, ("fund-coin", 0), 950);
    let next = step(&state, &buy);
    assert!(next.book.asks.is_empty());
    let bid = next.book.best_bid().expect("remainder rests");
    assert_eq!((bid.remaining, bid.escrow), (20, 20));
    assert_eq!(balance(&next, &buyer.address, Asset::Token), 30);
}

#[test]
fn matching_is_price_then_time_priority() {
    let (buyer, seller, state) = market();
    let seller2 = Identity::random();
    let mut state = state;
    state.unspent_tx_outs.push(utxo("fund-token2", 0, &seller2.address, 100, Asset::Token));
    // seller asks 1.2 first (worse price), then seller2 asks 1.0 (better).
    let state = step(&state, &place_sell(&seller, 1200, 40, ("fund-token", 0), 960));
    let state = step(&state, &place_sell(&seller2, 1000, 40, ("fund-token2", 0), 60));
    // A buy for 40 at 1.3 must fill seller2's cheaper ask, not seller's older one.
    let buy = place_buy(&buyer, 1300, 40, ("fund-coin", 0), 948);
    let next = step(&state, &buy);
    assert_eq!(balance(&next, &seller2.address, Asset::Coin), 40, "better price fills first");
    assert_eq!(balance(&next, &seller.address, Asset::Coin), 5, "worse price untouched");
    assert_eq!(next.book.best_ask().unwrap().owner, seller.address);
}

#[test]
fn cancelling_refunds_the_escrow_and_only_the_owner_can() {
    let (buyer, seller, state) = market();
    let sell = place_sell(&seller, 1500, 30, ("fund-token", 0), 970);
    let order_id = sell.id.clone();
    let state = step(&state, &sell);

    // A stranger (the buyer) cannot cancel it.
    let theft = buyer.build_tx(
        &[("fund-coin", 0)],
        vec![TxOut::new(&buyer.address, 1000, Asset::Coin)],
        TxKind::CancelOrder { order_id: order_id.clone() },
    );
    assert!(validate_standalone_transaction(&theft, &state).is_err());

    // The owner cancels with a COIN anchor; the TOKEN escrow comes back.
    let cancel = seller.build_tx(
        &[("anchor", 0)],
        vec![TxOut::new(&seller.address, 5, Asset::Coin)],
        TxKind::CancelOrder { order_id },
    );
    let next = step(&state, &cancel);
    assert!(next.book.asks.is_empty());
    assert_eq!(balance(&next, &seller.address, Asset::Token), 1000);
}

#[test]
fn escrow_dust_from_flooring_returns_to_the_buyer_when_the_bid_dies() {
    let (buyer, seller, state) = market();
    // Bid for 3 TOKEN at 0.333: escrow = ceil(3·333/1000) = 1 COIN.
    assert_eq!(coin_escrow(3, 333), 1);
    let bid_tx = place_buy(&buyer, 333, 3, ("fund-coin", 0), 999);
    let state = step(&state, &bid_tx);
    // A crossing sell fills all 3 at the bid's price: cost floor(0.999) = 0 COIN
    // (the seller genuinely gets nothing — sub-unit value), and the bid's 1
    // COIN escrow refunds to the buyer instead of vanishing.
    let sell = place_sell(&seller, 300, 3, ("fund-token", 0), 997);
    let next = step(&state, &sell);
    assert!(next.book.bids.is_empty());
    assert_eq!(balance(&next, &buyer.address, Asset::Coin), 1000, "escrow dust refunded");
    assert_eq!(balance(&next, &buyer.address, Asset::Token), 3);
}
