# Lecture 10 — The limit order book (`orderbook.rs`)

This module is the flagship of the Rust rebuild — the piece that didn't
exist in the original TypeScript project. It implements, entirely inside
consensus, the market mechanism every stock exchange runs: the **central
limit order book** (CLOB). Where the AMM said "trade now, at the formula's
price," the book says: **name your price and wait.**

## 1. Vocabulary of a real market

A **limit order** is a standing commitment: *"I will buy up to 40 TOKEN at
0.95 COIN each"* (a **bid**), or *"I will sell 25 TOKEN at 1.05"* (an
**ask**). Orders that don't execute immediately **rest** on the book,
visible to all.

```
        asks (sellers)                    bids (buyers)
        1.10 × 30                         0.98 × 12
        1.05 × 25   ← best ask            0.95 × 40   ← best bid
```

- The **spread** is the gap between best bid and best ask (here 0.95–1.05).
  Nobody's willing to trade inside it — yet.
- A **maker** places an order that rests, *making* liquidity. A **taker**
  places one that crosses the spread and executes against a resting order,
  *taking* liquidity. Send a buy at 1.06 and you'll fill against the 1.05
  ask instantly: you were the taker; the seller was the maker.

Contrast with Lecture 9's AMM: the book gives you *price certainty* (you'll
never pay more than your limit) but no *time certainty* (you may wait
forever). The AMM gives the reverse. This project runs **both mechanisms on
the same trading pair**, so arbitrageurs keep their prices aligned — if the
pool price drifts below the best bid, buy from the pool and hit the bid;
the profit closes the gap. Watch this live on the dashboard.

## 2. Integer prices: milli-COIN

```rust
pub const PRICE_SCALE: u64 = 1000;
```

A price like "0.95 COIN per TOKEN" is fractional, and consensus code
mustn't touch floats. Solution as old as accounting — pick a smaller unit:
prices are integer **milli-COIN per TOKEN**. 0.95 COIN = `price_milli:
950`. The REST API accepts a friendly `price: 0.95` and converts at the
border (`http.rs`); everything past the border is integers.

Two conversions define all the money math, and their *rounding directions*
are chosen with care:

```rust
/// COIN a fill of `amount` TOKEN costs — FLOORED (buyer-favorable).
pub fn coin_cost(amount: u64, price_milli: u64) -> u64 {
    (u128::from(amount) * u128::from(price_milli) / u128::from(PRICE_SCALE)) as u64
}

/// COIN a buyer must escrow to cover `amount` TOKEN — CEILED (always sufficient).
pub fn coin_escrow(amount: u64, price_milli: u64) -> u64 {
    (u128::from(amount) * u128::from(price_milli)).div_ceil(u128::from(PRICE_SCALE)) as u64
}
```

Why both? Coming right up.

## 3. Escrow: promises must be funded

Here's the first hard design problem. A resting bid is a *promise to pay
later*. What if the bidder spends their COIN in the meantime? On a real
exchange your broker locks the funds. This protocol does the same, in
consensus: **placing an order moves the funds out of your wallet and into
the book.**

`TxKind::PlaceOrder { side, price_milli, amount }`, validated
(`validate_place_order`) with the Lecture 9 pattern — net input must equal
the required lock *exactly*:

- a **buy** escrows `coin_escrow(amount, price_milli)` COIN (and must not
  touch TOKEN at all);
- a **sell** escrows `amount` TOKEN (any COIN inputs must return in full
  as change).

The escrowed value leaves the UTXO set and lives inside the `Order`:

```rust
pub struct Order {
    pub id: String,          // = the placing transaction's id
    pub owner: String,
    pub side: Side,
    pub price_milli: u64,
    pub remaining: u64,      // TOKEN still to be filled
    pub escrow: u64,         // funds still locked: COIN for a bid, TOKEN for an ask
    pub seq: u64,            // placement order — the "time" in price-time priority
}
```

It hasn't vanished — the conservation identity (Lecture 8 §4) now counts
three pots: wallets + AMM reserves + **book escrow** = total supply. Every
order-book test asserts this after every scenario.

Now the rounding question resolves. Escrow is **ceiled** so it provably
covers any way the order might fill; each fill's cost is **floored**
(buyer-favorable). Since `ceil(a+b) ≥ floor(a) + ceil(b)`, the ceiled
escrow always covers every split of partial fills — the comment in
`apply_place_order` notes the subtraction "never underflows," and a unit
test (`escrow_covers_every_fill`) checks the inequality. The flip side:
floors can leave a few milli-COIN of **dust** locked in a finished bid —
which is refunded the moment the order dies, so nothing leaks. Rounding
direction is not a detail in financial code; it's a solvency argument.

## 4. Matching: price-time priority, at the maker's price

The book keeps `bids` sorted best-first (highest price, ties broken by
older `seq` first) and `asks` likewise (lowest price first) —
`OrderBook::insert` maintains this, and two unit tests pin the exact
ordering. When a new order arrives, `apply_place_order` runs the **matching
engine** — inside the state transition, so every node replays identical
fills. For an incoming buy:

```rust
while remaining > 0 {
    let Some(best) = book.asks.first_mut() else { break };  // best-priced ask
    if best.price_milli > price_milli { break; }            // too expensive → stop
    let fill = remaining.min(best.remaining);
    let cost = coin_cost(fill, best.price_milli);           // ← the MAKER's price!
    escrow -= cost;
    payouts.push((best.owner.clone(), cost, Asset::Coin));  // maker receives COIN
    payouts.push((sender.clone(), fill, Asset::Token));     // taker receives TOKEN
    // ... decrement remaining/escrow; pop the ask if fully filled
}
```

The rules, in words:

1. **Best price first; among equal prices, oldest first.** That's
   *price-time priority* — the fairness rule of essentially every real
   exchange. Posting early at a price puts you at the front of that
   price's queue.
2. **Execution happens at the resting order's price.** You bid 1.00; the
   best ask was 0.95; you pay **0.95**. The taker gets *price improvement*;
   the maker gets exactly what they quoted. Why this way? The maker
   committed first, publicly — the taker chose to cross knowing the quote.
   Every real exchange does this too.
3. **Partial fills are normal.** Buy 50 when the best ask has 25: fill 25,
   move to the next ask if it's still within your limit, and **rest the
   remainder** on the book at your price.
4. **Price improvement frees escrow.** You escrowed at your limit (1.00)
   but paid the maker's 0.95 — the difference can't stay locked. On
   resting, the code recomputes the escrow needed for the remainder
   (`coin_escrow(remaining, price_milli)`) and refunds the excess
   immediately; on completion it refunds all leftover escrow including
   rounding dust.

All payouts — maker proceeds, taker proceeds, refunds — become
**protocol-derived UTXOs** appended after the transaction's signed outputs
(`payouts_to_utxos`, skipping zero amounts), exactly Lecture 9's mechanism.
Wallets need no new machinery: a fill just makes coins appear, spendable
like any others.

The incoming sell case mirrors the buy, with one extra move: when a resting
**bid** is fully consumed, its leftover escrow dust is refunded right there
(the moment the order dies).

## 5. Cancels: owner-only, anchor-authenticated

Orders don't expire; you cancel them. `TxKind::CancelOrder { order_id }`
must be signed by the order's owner (`NotOrderOwner` otherwise), and — like
`removeLiquidity` — carries no real value in its signed part, so it
authenticates with the **COIN anchor** pattern: one COIN input returned in
full as change, existing only to prove identity. Applying the cancel
removes the order and refunds its entire remaining escrow (COIN for a bid,
TOKEN for an ask) as a protocol-derived UTXO.

Note the id design: an order's id *is the id of the transaction that placed
it* — one order per transaction, no separate id space, and you cannot forge
a cancel target you don't know. The book's `next_seq` counter stamps each
order's age for the time-priority tiebreak.

## 6. Why put an order book on-chain at all?

Real decentralized exchanges mostly chose AMMs, and this module teaches
why, by contrast. A CLOB is chatty: market makers constantly place, adjust,
and cancel quotes — every one a signed transaction paying its way into a
block, visible in the mempool before inclusion (front-running bait), and
executed only at ~10-second block ticks. An AMM needs *zero* standing
quotes: the formula is always there. That's why AMMs won on-chain, and why
serious on-chain books (dYdX, Serum) ended up on specialized fast chains.

Here, block time is 10 seconds and transactions are free of gas, so the
book thrives — the simulator's makers (Lecture 14) keep a live two-sided
spread around fair value, cancel stale quotes, and let you watch spread,
depth, and arbitrage-versus-the-AMM in real time. Two market structures,
one pair, one laboratory: spread (the book's cost of immediacy) versus
slippage (the AMM's) is a comparison most people only read about.

## 7. Check your understanding

1. The best ask is 950 × 30 TOKEN. I place a buy: 50 TOKEN at 1000. What
   happens? (Fill 30 at **950** — 28,500 milli = 28 COIN floored... work it
   through with `coin_cost(30, 950)` = 28. A 20-TOKEN bid rests at 1000
   with fresh escrow `coin_escrow(20, 1000)` = 20 COIN; excess escrow from
   both the price improvement and the flooring refunds at once.)
2. Who can cancel order `X`, and how does the protocol know? (Only its
   owner — proven by signature over a COIN-anchor transaction naming `X`.)
3. Where does escrowed COIN appear in the conservation identity? (Third
   pot: `book.coin_escrow_total()`.)

→ [Lecture 11: Wallets](11-wallets.md)
