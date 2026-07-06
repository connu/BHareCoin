# Lecture 9 — The AMM: a market with no counterparty (`amm.rs`)

We now have money (COIN), a second asset (TOKEN), and a ledger that can host
typed operations. Time to build a marketplace. This lecture covers the
**automated market maker** — the mechanism behind Uniswap, which upended
finance by making a market out of a formula and a pot of assets. Lecture 10
builds its classical rival; this one is stranger and simpler.

## 1. The problem with normal markets

A traditional exchange matches *people*: for you to buy, someone must sell,
at a price you both accept, at the same time. That works when a market is
thick with traders. But a brand-new asset has nobody quoting prices — no
**liquidity**. Who makes a market when there's no market yet?

The AMM's answer is radical: **remove the counterparty entirely.** Create a
pot — a *pool* — holding both assets:

```rust
pub struct Pool {
    pub reserve_coin: u64,
    pub reserve_token: u64,
    pub total_shares: u64,
}
```

Anyone may trade against the pot at any time. The price isn't quoted by
anyone; it's implied by a rule about the pot's contents.

## 2. The constant product: x · y = k

The rule (Uniswap's, exactly): **a trade must leave the product of the
reserves unchanged.**

```
reserve_coin × reserve_token = k   (before) = k (after)
```

Feel it with numbers. Pool: 800 COIN × 800 TOKEN → k = 640,000.

- You pay in 200 COIN → coin side becomes 1,000. Token side must become
  640,000 / 1,000 = 640. The pool pays out 800 − 640 = **160 TOKEN**.
  You paid 200/160 = 1.25 COIN per TOKEN.
- Someone repeats the same trade: coin 1,000 → 1,200, token must be
  640,000/1,200 ≈ 533, they receive only ≈107 TOKEN — 1.87 COIN each.

Three properties emerged without anyone designing them:

1. **A price.** For a tiny trade, price ≈ `reserve_coin / reserve_token` —
   the *spot price* (`get_spot_price`, and note it returns `f64`: floats
   are fine there because spot price is display-only; it never feeds
   consensus).
2. **Slippage.** Big trades get worse prices — your own trade moves the
   ratio against you. The curve `y = k/x` is a hyperbola: push x far,
   y responds violently.
3. **Unlimited liquidity, asymptotically awful.** The pool can never be
   emptied: buying *all* the TOKEN would cost infinite COIN. There is
   always a price; it just might be terrible. Contrast the order book,
   which can literally run out of offers.

Slippage is the mechanism that lets **arbitrage** keep the price honest.
If the pool price drifts below the wider market's, buying cheap TOKEN here
is free money — and that very buying pushes the pool price back up. In this
project the "wider market" is the simulator's drifting fair value plus the
order book, and you can watch the pool chase both (Lecture 14).

## 3. The swap formula, in integers

```rust
pub fn get_swap_output(pool: &Pool, asset_in: Asset, amount_in: u64) -> u64 {
    // (x + Δx·(1−fee)) · (y − Δy) = x·y, solved for Δy:
    let amount_in_with_fee = u128::from(amount_in) * (10_000 - POOL_FEE_BPS);
    let out = amount_in_with_fee * u128::from(reserve_out)
        / (u128::from(reserve_in) * 10_000 + amount_in_with_fee);
    u64::try_from(out).expect("swap output is bounded by the reserve")
}
```

Two things beyond the algebra:

**The fee.** `POOL_FEE_BPS = 30` — thirty *basis points*, i.e. 0.3% (a
basis point is a hundredth of a percent; fractions expressed as integer
bps is how this codebase avoids floats). Only 99.7% of your input
"counts" toward the constant-product calculation, but 100% lands in the
reserves — so every trade leaves the pool slightly *richer* than k
demanded. That growth is the liquidity providers' income (§5).

**The integer discipline.** Multiply in `u128` (can't overflow: both
factors are ≤ 2⁶⁴), divide once at the end — integer division **floors**,
i.e. rounds *against* the trader, in the pool's favor. Every node computes
the identical result, bit for bit. There is no floating point anywhere a
reserve is touched.

## 4. Swap transactions: part UTXO, part protocol-derived

Here's the design puzzle. Lecture 7's conservation rule says a transfer
can't output an asset it didn't input. But a swap is *cross-asset by
definition*: COIN goes in, TOKEN comes out. Who writes the TOKEN output,
and how is its amount kept honest?

The answer shapes every market operation in this codebase, so learn the
pattern here:

- The **signed part** of a swap is ordinary UTXO mechanics: inputs in the
  input asset, and signed outputs that may only be *change in that same
  asset back to the sender*. `validate_swap` checks the net input (inputs −
  change) equals the declared `amount_in` **exactly**.
- The **proceeds** are *not* in the signed transaction at all. When the
  swap is applied, the protocol itself computes `get_swap_output(...)` and
  appends a **protocol-derived UTXO** paying the sender — see `apply_swap`
  build an `UnspentTxOut` with the tx's id and the next output index.

The sender never states what they receive; *every node derives it from
pool state*. There is nothing to lie about. The module comment calls this
"part-UTXO, part-account-model," and Lecture 10's order book reuses it for
fills and refunds.

One more validator line matters to traders:

```rust
if out < min_amount_out {
    return Err(TxError::Slippage { actual: out, minimum: min_amount_out });
}
```

`min_amount_out` is the swapper's self-declared worst acceptable outcome,
signed into the transaction (it's a `TxKind::Swap` field — Lecture 7 §3).
Between signing and inclusion, other trades may move the price; this bound
says "if the world has shifted more than I tolerate, reject me." Note the
interlock with the mempool (Lecture 8 §5): a pending swap whose bound is
violated by a newer block gets silently dropped at revalidation. Slippage
protection on real chains is exactly this.

## 5. Liquidity providers: who fills the pot?

The pool's assets come from **liquidity providers** (LPs), who deposit both
assets and receive **shares** — claims on a fraction of the pool:

```rust
pub fn shares_for_deposit(pool: &Pool, amount_coin: u64, amount_token: u64) -> u64 {
    if pool.total_shares == 0 {
        (u128::from(amount_coin) * u128::from(amount_token)).isqrt() as u64
    } else {
        (u128::from(amount_token) * u128::from(pool.total_shares)
            / u128::from(pool.reserve_token)) as u64
    }
}
```

- **The first depositor sets the price.** An empty pool has no opinion;
  whatever ratio you deposit *is* the initial price. Your shares are
  `√(coin × token)` — the geometric mean (Uniswap's convention; it makes
  initial shares scale linearly with deposit size and independent of the
  price you chose).
- **Everyone after must match the current ratio** (`validate_add_liquidity`
  recomputes the required COIN side and rejects mismatches — otherwise
  you'd be moving the price for free), and receives shares in proportion
  to the fraction of the pool they add.

Withdrawal (`RemoveLiquidity { shares }`) burns shares for a pro-rata slice
of **both** reserves:

```rust
coin_out  = shares × reserve_coin  / total_shares
token_out = shares × reserve_token / total_shares
```

Because fees swelled the reserves while your shares were outstanding, your
slice is worth more than you deposited — *that* is LP income. (The flip
side, "impermanent loss" when the price moves against the pool, is real
and observable here too — compare withdrawing after a big price move
against just having held.)

Notice how removal is authenticated. The transaction needs no asset inputs
— you're claiming from the pool, not spending coins. But an unsigned claim
would be forgeable. Solution: the **COIN anchor** — the transaction must
include at least one COIN input *returned to the sender in full as change*.
It moves no value; it exists purely so there's something to sign and an
authorized sender to pay. Three operations use this trick (`issue`,
`removeLiquidity`, `cancelOrder`); `wallet.rs` calls the helper
`coin_anchor` (Lecture 11).

## 6. Consensus totals

`apply_swap`, `apply_add_liquidity`, `apply_remove_liquidity` each return
an `AmmDelta { pool, lp_shares, extra_outputs }` — the new pool, the new
share table, the protocol-derived payouts — which `apply_transaction`
(Lecture 8) folds into the next `LedgerState`. The pool is *consensus
state*: every node maintains identical reserves, which is why the
conservation identity can count `pool.reserve_coin` as one of its pots.

The AMM's price is always available but always slips. What if you'd rather
name your price and wait? That market exists here too — and comparing the
two mechanisms side by side is one of the best lessons this laboratory
offers.

→ [Lecture 10: The limit order book](10-the-order-book.md)
