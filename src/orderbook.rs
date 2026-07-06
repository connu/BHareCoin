//! The on-chain limit order book (CLOB) — the discrete-counterparty market
//! structure, alongside the AMM's continuous one. Users choose: take the
//! pool's always-available price (AMM) or name their own price and wait for a
//! counterparty (book). Arbitrageurs keep the two aligned.
//!
//! Mechanics, all enforced by consensus and replayed identically on every node:
//!
//! - One market: TOKEN priced in COIN. Prices are integer **milli-COIN per
//!   TOKEN** (`PRICE_SCALE` = 1000), so consensus never touches a float.
//! - Placing an order escrows funds into the book: a buy locks
//!   `ceil(amount·price/1000)` COIN, a sell locks `amount` TOKEN. Escrowed
//!   value leaves the UTXO set and lives in the book (still counted by the
//!   conservation identity).
//! - Matching is deterministic **price-time priority**: an incoming order
//!   fills against the best-priced resting orders first (ties broken by age),
//!   always executing at the RESTING order's price — the taker gets price
//!   improvement, the maker gets the price they asked for.
//! - Fills, refunds, and cancels pay out as protocol-derived UTXOs (like AMM
//!   swap proceeds), so wallets need no new machinery to spend them.
//! - Because floors round in the buyer's favor mid-fill, a bid can finish
//!   with unspent escrow dust; it is refunded the moment the order dies.

use serde::{Deserialize, Serialize};

use crate::transaction::{
    get_authorised_sender, net_input, require_outputs_are_sender_change, sum_inputs, sum_outputs,
    Asset, Side, Transaction, TxError, TxKind, UnspentTxOut,
};

/// Prices are integers: milli-COIN per TOKEN.
pub const PRICE_SCALE: u64 = 1000;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Order {
    /// The id of the transaction that placed it — one order per transaction.
    pub id: String,
    pub owner: String,
    pub side: Side,
    pub price_milli: u64,
    /// TOKEN still to be filled.
    pub remaining: u64,
    /// Funds still locked in the book: COIN for a bid, TOKEN for an ask
    /// (asks always have `escrow == remaining`).
    pub escrow: u64,
    /// Placement sequence number — the "time" in price-time priority.
    pub seq: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OrderBook {
    /// Buy orders, best (highest price, then oldest) first.
    pub bids: Vec<Order>,
    /// Sell orders, best (lowest price, then oldest) first.
    pub asks: Vec<Order>,
    pub next_seq: u64,
}

/// COIN a fill of `amount` TOKEN costs at `price_milli` — floored, so the
/// buyer keeps the sub-milli dust until their order dies.
pub fn coin_cost(amount: u64, price_milli: u64) -> u64 {
    (u128::from(amount) * u128::from(price_milli) / u128::from(PRICE_SCALE)) as u64
}

/// COIN a buyer must escrow to cover `amount` TOKEN at `price_milli` — ceiled,
/// so the escrow always covers every possible fill.
pub fn coin_escrow(amount: u64, price_milli: u64) -> u64 {
    (u128::from(amount) * u128::from(price_milli)).div_ceil(u128::from(PRICE_SCALE)) as u64
}

impl OrderBook {
    pub fn find(&self, order_id: &str) -> Option<&Order> {
        self.bids.iter().chain(self.asks.iter()).find(|o| o.id == order_id)
    }

    pub fn best_bid(&self) -> Option<&Order> {
        self.bids.first()
    }

    pub fn best_ask(&self) -> Option<&Order> {
        self.asks.first()
    }

    /// Total COIN locked in resting bids — part of the money supply identity.
    pub fn coin_escrow_total(&self) -> u64 {
        self.bids.iter().map(|o| o.escrow).sum()
    }

    /// Total TOKEN locked in resting asks — part of the token supply identity.
    pub fn token_escrow_total(&self) -> u64 {
        self.asks.iter().map(|o| o.escrow).sum()
    }

    fn insert(&mut self, order: Order) {
        match order.side {
            Side::Buy => {
                let at = self
                    .bids
                    .iter()
                    .position(|o| {
                        (o.price_milli, std::cmp::Reverse(o.seq))
                            < (order.price_milli, std::cmp::Reverse(order.seq))
                    })
                    .unwrap_or(self.bids.len());
                self.bids.insert(at, order);
            }
            Side::Sell => {
                let at = self
                    .asks
                    .iter()
                    .position(|o| {
                        (o.price_milli, o.seq) > (order.price_milli, order.seq)
                    })
                    .unwrap_or(self.asks.len());
                self.asks.insert(at, order);
            }
        }
    }
}

/// What an order transaction does to protocol state: the new book plus the
/// protocol-derived payouts (fills, refunds).
pub struct BookDelta {
    pub book: OrderBook,
    pub extra_outputs: Vec<UnspentTxOut>,
}

// ---- PLACE ORDER ----

pub fn validate_place_order(
    tx: &Transaction,
    unspent_tx_outs: &[UnspentTxOut],
) -> Result<(), TxError> {
    let TxKind::PlaceOrder { side, price_milli, amount } = &tx.kind else {
        return Err(TxError::BadOrder("not a placeOrder transaction".into()));
    };
    let sender = get_authorised_sender(tx, unspent_tx_outs)?;
    if *amount == 0 || *price_milli == 0 {
        return Err(TxError::BadOrder("amount and price must be positive".into()));
    }
    require_outputs_are_sender_change(tx, &sender)?;
    match side {
        Side::Buy => {
            // Lock exactly the escrow the order can spend; change only in COIN.
            let escrow = coin_escrow(*amount, *price_milli);
            if escrow == 0 {
                return Err(TxError::BadOrder("order value rounds to zero COIN".into()));
            }
            if sum_inputs(tx, unspent_tx_outs, Asset::Token) != 0
                || sum_outputs(tx, Asset::Token) != 0
            {
                return Err(TxError::BadOrder("a buy order must not touch TOKEN".into()));
            }
            if net_input(tx, unspent_tx_outs, Asset::Coin) != Some(escrow) {
                return Err(TxError::BadOrder(format!(
                    "buy must escrow exactly ceil(amount×price/{PRICE_SCALE}) = {escrow} COIN"
                )));
            }
        }
        Side::Sell => {
            // Lock exactly the TOKEN being sold; any COIN inputs return as change.
            if net_input(tx, unspent_tx_outs, Asset::Token) != Some(*amount) {
                return Err(TxError::BadOrder(format!(
                    "sell must escrow exactly {amount} TOKEN"
                )));
            }
            if sum_inputs(tx, unspent_tx_outs, Asset::Coin) != sum_outputs(tx, Asset::Coin) {
                return Err(TxError::BadOrder(
                    "sell must return any COIN inputs in full as change".into(),
                ));
            }
        }
    }
    Ok(())
}

/// Apply an already-validated order: match it against the book (price-time
/// priority, maker's price), pay out fills immediately, rest any remainder.
pub fn apply_place_order(
    tx: &Transaction,
    unspent_tx_outs: &[UnspentTxOut],
    book: &OrderBook,
) -> BookDelta {
    let sender = get_authorised_sender(tx, unspent_tx_outs).expect("order was validated");
    let TxKind::PlaceOrder { side, price_milli, amount } = tx.kind else {
        unreachable!("apply_place_order is only called on placeOrder");
    };
    let mut book = book.clone();
    let seq = book.next_seq;
    book.next_seq += 1;

    // Payouts accumulate as (address, amount, asset) and become UTXOs at the end.
    let mut payouts: Vec<(String, u64, Asset)> = Vec::new();
    let mut remaining = amount;

    match side {
        Side::Buy => {
            let mut escrow = coin_escrow(amount, price_milli);
            while remaining > 0 {
                let Some(best) = book.asks.first_mut() else { break };
                if best.price_milli > price_milli {
                    break;
                }
                let fill = remaining.min(best.remaining);
                let cost = coin_cost(fill, best.price_milli);
                escrow -= cost; // floors sum below the ceiled escrow, never underflows
                payouts.push((best.owner.clone(), cost, Asset::Coin)); // maker's COIN
                payouts.push((sender.clone(), fill, Asset::Token)); // taker's TOKEN
                best.remaining -= fill;
                best.escrow -= fill;
                remaining -= fill;
                if best.remaining == 0 {
                    book.asks.remove(0);
                }
            }
            if remaining > 0 {
                // Rest the remainder at our limit; refund escrow freed by
                // price improvement on the filled part.
                let keep = coin_escrow(remaining, price_milli);
                payouts.push((sender.clone(), escrow - keep, Asset::Coin));
                book.insert(Order {
                    id: tx.id.clone(),
                    owner: sender.clone(),
                    side: Side::Buy,
                    price_milli,
                    remaining,
                    escrow: keep,
                    seq,
                });
            } else {
                payouts.push((sender.clone(), escrow, Asset::Coin)); // leftover dust
            }
        }
        Side::Sell => {
            while remaining > 0 {
                let Some(best) = book.bids.first_mut() else { break };
                if best.price_milli < price_milli {
                    break;
                }
                let fill = remaining.min(best.remaining);
                let cost = coin_cost(fill, best.price_milli);
                best.escrow -= cost;
                payouts.push((sender.clone(), cost, Asset::Coin)); // taker's COIN
                payouts.push((best.owner.clone(), fill, Asset::Token)); // maker's TOKEN
                best.remaining -= fill;
                remaining -= fill;
                if best.remaining == 0 {
                    // The bid is done: refund whatever escrow the floors left behind.
                    payouts.push((best.owner.clone(), best.escrow, Asset::Coin));
                    book.bids.remove(0);
                }
            }
            if remaining > 0 {
                book.insert(Order {
                    id: tx.id.clone(),
                    owner: sender.clone(),
                    side: Side::Sell,
                    price_milli,
                    remaining,
                    escrow: remaining,
                    seq,
                });
            }
        }
    }

    BookDelta { book, extra_outputs: payouts_to_utxos(&tx.id, tx.tx_outs.len() as u64, payouts) }
}

// ---- CANCEL ORDER ----

pub fn validate_cancel_order(
    tx: &Transaction,
    unspent_tx_outs: &[UnspentTxOut],
    book: &OrderBook,
) -> Result<(), TxError> {
    let TxKind::CancelOrder { order_id } = &tx.kind else {
        return Err(TxError::BadOrder("not a cancelOrder transaction".into()));
    };
    let sender = get_authorised_sender(tx, unspent_tx_outs)?;
    let order = book.find(order_id).ok_or_else(|| TxError::UnknownOrder(order_id.clone()))?;
    if order.owner != sender {
        return Err(TxError::NotOrderOwner(order_id.clone()));
    }
    // Authenticate with a COIN input that is returned to the sender in full —
    // the refunded escrow is appended by the protocol.
    let coin_in = sum_inputs(tx, unspent_tx_outs, Asset::Coin);
    if coin_in == 0 || coin_in != sum_outputs(tx, Asset::Coin) {
        return Err(TxError::BadOrder("needs a COIN input returned unspent as change".into()));
    }
    if sum_inputs(tx, unspent_tx_outs, Asset::Token) != 0 || sum_outputs(tx, Asset::Token) != 0 {
        return Err(TxError::BadOrder("signed part must be COIN change only".into()));
    }
    require_outputs_are_sender_change(tx, &sender)?;
    Ok(())
}

pub fn apply_cancel_order(tx: &Transaction, book: &OrderBook) -> BookDelta {
    let TxKind::CancelOrder { order_id } = &tx.kind else {
        unreachable!("apply_cancel_order is only called on cancelOrder");
    };
    let mut book = book.clone();
    let mut payouts = Vec::new();
    for (orders, refund_asset) in [
        (&mut book.bids, Asset::Coin),
        (&mut book.asks, Asset::Token),
    ] {
        if let Some(at) = orders.iter().position(|o| &o.id == order_id) {
            let order = orders.remove(at);
            payouts.push((order.owner, order.escrow, refund_asset));
        }
    }
    BookDelta { book, extra_outputs: payouts_to_utxos(&tx.id, tx.tx_outs.len() as u64, payouts) }
}

/// Turn accumulated payouts into protocol-derived UTXOs appended after the
/// transaction's signed outputs, skipping zero amounts (a UTXO of 0 is not
/// spendable and would just be noise).
fn payouts_to_utxos(
    tx_id: &str,
    first_index: u64,
    payouts: Vec<(String, u64, Asset)>,
) -> Vec<UnspentTxOut> {
    let mut index = first_index;
    payouts
        .into_iter()
        .filter(|(_, amount, _)| *amount > 0)
        .map(|(address, amount, asset)| {
            let utxo = UnspentTxOut::new(tx_id, index, address, amount, asset);
            index += 1;
            utxo
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escrow_covers_every_fill() {
        // ceil escrow >= sum of floored fills, whatever the split
        let (amount, price) = (7, 333);
        let escrow = coin_escrow(amount, price);
        let split: u64 = (0..amount).map(|_| coin_cost(1, price)).sum();
        assert!(escrow >= split);
        assert!(escrow >= coin_cost(amount, price));
    }

    #[test]
    fn bids_sort_high_price_then_age() {
        let mut book = OrderBook::default();
        let order = |price, seq| Order {
            id: format!("o{price}-{seq}"),
            owner: "a".into(),
            side: Side::Buy,
            price_milli: price,
            remaining: 1,
            escrow: 1,
            seq,
        };
        book.insert(order(1000, 0));
        book.insert(order(2000, 1));
        book.insert(order(2000, 2));
        book.insert(order(500, 3));
        let prices: Vec<_> = book.bids.iter().map(|o| (o.price_milli, o.seq)).collect();
        assert_eq!(prices, vec![(2000, 1), (2000, 2), (1000, 0), (500, 3)]);
    }

    #[test]
    fn asks_sort_low_price_then_age() {
        let mut book = OrderBook::default();
        let order = |price, seq| Order {
            id: format!("o{price}-{seq}"),
            owner: "a".into(),
            side: Side::Sell,
            price_milli: price,
            remaining: 1,
            escrow: 1,
            seq,
        };
        book.insert(order(1000, 0));
        book.insert(order(500, 1));
        book.insert(order(500, 2));
        book.insert(order(2000, 3));
        let prices: Vec<_> = book.asks.iter().map(|o| (o.price_milli, o.seq)).collect();
        assert_eq!(prices, vec![(500, 1), (500, 2), (1000, 0), (2000, 3)]);
    }
}
