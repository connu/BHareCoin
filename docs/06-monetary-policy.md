# Lecture 6 — Monetary policy (`monetary.rs`)

`src/monetary.rs` is 47 lines. It is the smallest module in the project and
it answers the biggest civilian question about cryptocurrency: *where does
the money come from, and who decides how much there is?*

The answer, in this system: **the money comes from block rewards, and
nobody decides — arithmetic does.** The module's header comment calls
itself the synthetic economy's "central bank charter," with the crucial
difference that this central bank is a fixed, public, forty-line algorithm
that every node runs identically. (It *has* to be identical everywhere: if
two nodes disagreed about a block's reward, they'd disagree about whether
the block is valid — a chain split. That's why this all lives in one file.)

## 1. The block subsidy

```rust
pub const INITIAL_BLOCK_REWARD: u64 = 50;
pub const HALVING_INTERVAL: u64 = 50;

pub fn get_block_reward(block_index: u64) -> u64 {
    if block_index == 0 {
        return 0; // genesis mints nothing
    }
    let halvings = (block_index - 1) / HALVING_INTERVAL;
    if halvings >= 64 {
        return 0;
    }
    INITIAL_BLOCK_REWARD >> halvings
}
```

Each block entitles its minter to newly created COIN — the **subsidy**.
Blocks 1–50 pay 50 COIN each. Then the reward **halves**: blocks 51–100 pay
25, then 12, 6, 3, 1... and then nothing, forever.

The `>>` is a right bit-shift: `50 >> n` is 50 divided by 2ⁿ, in integers.
So the sequence is 50, 25, 12 (not 12.5 — integer division floors), 6, 3,
1, 0. The `halvings >= 64` guard exists because shifting a 64-bit number by
64+ bits is undefined behavior territory in most languages and a panic in
debug Rust — the guard makes "so many halvings the reward is zero" explicit.

This is Bitcoin's exact design with the dials turned way down: Bitcoin
starts at 50 BTC and halves every 210,000 blocks (~4 years); we halve every
**50 blocks**, which at a 10-second block time means **about every 8
minutes**. Deliberate, and stated in the comment: you should be able to
*watch* the supply curve bend during one coffee break, not one decade.

## 2. The hard cap: scarcity by geometry

Sum the whole emission schedule:

```
50 blocks × 50  = 2500
50 blocks × 25  = 1250
50 blocks × 12  =  600
50 blocks × 6   =  300
50 blocks × 3   =  150
50 blocks × 1   =   50
                 ─────
                  4850 COIN, ever.
```

That's what `get_max_supply()` computes — iterate the eras, stop when the
reward hits zero:

```rust
pub fn get_max_supply() -> u64 {
    (0..64)
        .map(|era| (INITIAL_BLOCK_REWARD >> era) * HALVING_INTERVAL)
        .take_while(|&reward| reward > 0)
        .sum()
}
```

A halving reward is a geometric series: it *converges*. No meeting, no
vote, no printing press — the total money supply approaches 4,850 COIN
asymptotically because dividing by two repeatedly reaches zero. Bitcoin's
version of this number is the famous 21 million. The dashboard shows
supply-issued-percent climbing toward 100% and slowing as it goes:
disinflation by arithmetic, not by decree.

Two smaller functions round out the module: `get_cumulative_reward(height)`
— total subsidy minted by a given height, which Lecture 8 will elevate into
a system-wide conservation law — and `blocks_until_next_halving`, purely
for the dashboard's countdown widget.

## 3. Fees are not issuance

```rust
/// Fees don't appear here: a fee moves existing coins to the minter,
/// it never creates any.
```

This distinction confuses people endlessly, so let's nail it:

- The **subsidy** is *new* money, created from nothing, by protocol rule.
- A **fee** is *old* money: a transaction hands some of its input coins to
  the minter as a tip for inclusion (mechanically, in Lecture 7: fee =
  inputs − outputs). Fees change who holds coins, never how many exist.

One block's coinbase pays the minter `subsidy + total fees` in a single
output, but only the subsidy portion touches the money supply.

Why do fees exist at all? Two reasons, both visible in this lab. First,
spam resistance — writing to a ledger replicated on every node in the
world should cost *something*. Second — look at the schedule above —
**the subsidy runs out.** After block 300 here (year ~2140 for Bitcoin),
fees are the *only* payment for the security work of minting. The long-term
economic bet of every capped-supply chain is that fees alone will fund
security. Because halvings take minutes here, you can actually watch the
minter's revenue mix shift from subsidy-dominated toward fee-dominated on
the dashboard's fee chart.

## 4. Why a fixed supply? (a macroeconomics minute)

A real central bank manages money supply *responsively* — expanding in
crises, tightening in booms. An algorithmic fixed supply is the opposite
philosophy: **predictability over flexibility**. Holders know with
certainty there will never be more than 4,850 COIN; no authority can
inflate their savings away. The cost is that the money supply can't respond
to anything — no lender of last resort, no stimulus.

This project doesn't argue for either side; it gives you a laboratory where
one side's rules run visibly. The `economics.rs` snapshot (Lecture 14) even
reports `issuance_per_block_pct` — new coins per block as a share of
supply, i.e. the instantaneous inflation rate — trending toward zero.

And the second asset, TOKEN? Its supply rule lives elsewhere (a fixed
1,000,000 cap enforced at issuance — Lectures 7–8), because TOKEN isn't
money-of-the-realm; it's a capped *asset* that trades against COIN. One
economy, two assets, two different supply stories — which is exactly what
makes the markets in Lectures 9–10 interesting.

## 5. Check your understanding

1. Block 51 is minted. What's the subsidy? (25 — the first halving is
   *after* block 50; check the `(block_index - 1) / HALVING_INTERVAL`
   arithmetic.)
2. A block at height 120 includes transfers paying 7 COIN in fees. What
   does the coinbase pay? (25 + 7 = 32; height 120 is in the second era.)
3. Does total COIN supply ever *decrease* here? (No — nothing burns COIN.
   Transfers conserve it, fees redistribute it. Non-COIN assets, we'll see,
   must balance *exactly* in a transfer, so they can't even be burned by
   accident.)

We now know how much money exists. We still don't know what "owning" any of
it means mechanically. That's the deepest lecture in the series, and it's
next.

→ [Lecture 7: Transactions and the UTXO model](07-transactions-utxo.md)
