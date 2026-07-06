# Lecture 14 — The synthetic economy (`economics.rs`, `simulator.rs`)

The finale. Everything so far built a *correct* system; these two modules
make it an *interesting* one — a macroeconomics laboratory. `simulator.rs`
populates the world with autonomous actors so the economy has a pulse;
`economics.rs` is the instrument panel that measures it. Neither touches
consensus: you could delete both files and the blockchain would still
validate, mint, and sync. That separation — visible in the code as "floats
are allowed here, because nothing here feeds back into state" — is itself
the last design lesson of the series.

## 1. Why simulate?

A real blockchain's economics emerge from millions of humans. A laboratory
chain has one user: you. Without traffic there's nothing to measure — no
fees, no price discovery, no inequality dynamics. So we *populate* the
world:

```rust
const PROFILES: [ActorProfile; 10] = [
    ActorProfile { name: "Whale",    weight: 40, activity: 0.2 },
    ActorProfile { name: "Exchange", weight: 25, activity: 0.9 },
    ActorProfile { name: "Merchant", weight: 8,  activity: 0.7 },
    ActorProfile { name: "Fund",     weight: 15, activity: 0.4 },
    ActorProfile { name: "Alice",    weight: 3,  activity: 0.6 },
    // ... Bob, Carol, Dave, Erin, Frank
];
```

`weight` is each actor's share when the treasury seeds the economy — the
**initial wealth distribution**, deliberately unequal (the Whale starts
with 40× Frank's stake). `activity` is how often they act. The cast is a
caricature of a real economy: a rarely-moving whale, a hyperactive
exchange, a merchant with steady flow, retail traders.

The honest boundary, from the module header, is worth quoting:

> Every actor is a real wallet with a real keypair signing real
> transactions against the real ledger — nothing here bypasses consensus.
> We just have a god's-eye ability to CREATE participants and fund them.

The simulator is a *user* of Lectures 7–11, not an extension of them. Every
actor transaction goes through the same wallet builders, the same mempool
validation, the same blocks.

## 2. The bootstrap: an economy's big bang

Watch the phases when you run `SIM=1` (driven by `seed` +
`bootstrap_market`, each step gated on on-chain state so block timing never
breaks the sequence):

1. **Primitive accumulation.** Only the treasury (the node's wallet) mints
   blocks, earning the block subsidy. For the first minute or so it's the
   only holder.
2. **Seeding.** Once the treasury holds >400 COIN, it pays each actor
   their weighted share. Inequality is born.
3. **Token genesis.** The treasury issues 200,000 TOKEN (a `TxKind::Issue`,
   bounded by the 1M cap).
4. **Market genesis.** It seeds the AMM with 800 COIN + 800 TOKEN — as
   first liquidity provider, *setting the initial price* at 1.0 (Lecture 9
   §5).
5. **Inventory.** Each actor receives 200 TOKEN, so everyone can trade
   both sides.
6. **Life.** The simulator ticks every second, and the dashboard starts
   moving.

## 3. What the actors do

Each tick, each chosen actor rolls a die across four behaviors — and the
mix is a tiny market-microstructure course:

**Arbitrage the AMM (40%).** A slowly drifting **reference price** — a
bounded random walk, `reference_price × (1 ± 2.5%)`, clamped to [0.25, 4.0]
— stands in for the asset's changing "fundamental value." If the pool's
spot price is below it, TOKEN is cheap: buy (pushing the pool price up);
above: sell. Near it: coin-flip noise. This loop is *why* the AMM price
tracks fair value on the chart — arbitrage, not decree (Lecture 9 §2 made
the promise; this code keeps it).

**Make markets on the book (25%).** Rest a limit order 0.5–4% *off* the
passive side of fair value — buys below, sells above (`build_limit_order`).
That's textbook market making: quote both sides of where you think the
price is, earn the spread. This is why the order book always shows a live
two-sided spread.

**Cancel stale quotes (10%).** If a resting order has drifted >10% from
fair value, cancel it (`build_cancel`) — because a quote you've forgotten
about is a free option for everyone else ("getting picked off," in trader
slang).

**Just pay someone (25%).** Ordinary transfers of 1–15% of balance with a
1–3 COIN fee — the "real economy" traffic that keeps velocity and the fee
market alive.

Ten actors, four simple rules, and the emergent result is a functioning
two-venue market: the book's spread straddles the AMM's price, both chase
the drifting fair value, and arbitrage keeps them aligned. Nobody
programmed *that*; it fell out of incentives — which is rather the point
of economics.

## 4. The instrument panel (`economics.rs`)

Pure functions from chain + state to numbers. The highlights, each a small
economics lesson:

**Total supply, verified.** `get_total_supply` sums the three pots —
wallet UTXOs + AMM COIN reserve + bid escrow — and the dashboard shows it
equal to `get_cumulative_reward(height)`, always. Lecture 8's conservation
identity, live on screen.

**The Gini coefficient.** The canonical inequality number: 0 = everyone
holds the same, 1 = one address holds everything. `get_gini` implements
the standard formula over sorted balances; the **Lorenz curve**
(`get_lorenz_curve`) is its graphical twin — "the poorest p% hold what
share of wealth?" — where the sag below the diagonal *is* the Gini. Watch
it after seeding (high — the Whale), through trading (drifting), and
consider Lecture 5's observation that staking rewards compound to the
already-rich. Wealth dynamics as a lab exercise.

**Velocity of money.** Recent transaction volume ÷ supply: how hard each
coin works. A famous, slippery macro quantity (think MV = PQ) that here
you can perturb — crank `POST /sim/intensity` and watch velocity respond.

**The fee market and block times.** Per-block fee revenue (cleanly
computed as coinbase output − known subsidy) and the block-time series
that shows the difficulty thermostat (Lecture 5 §3) hunting around its
10-second target.

**Market history.** `get_market_history` *replays the whole chain*
(Lecture 8's fold, reused a third time!) to reconstruct the pool price
after every block, plus AMM and book volume per block — the price chart's
data. Analytics recomputes history rather than logging it: the log is
always sufficient.

A last look at the float boundary: all of this is `f64` — Gini, velocity,
prices. That's *allowed* precisely because these values are read-only
views. The type of a module's outputs tells you its trust level:
`u64`/`u128` in, consensus; `f64` out, commentary.

## 5. Where the curriculum points next

The `context.md` file lists the roads not yet taken, each a fine exercise:

- **Consensus depth:** minter signatures on blocks → double-sign detection
  → slashing → checkpoint finality. (What makes real PoS *secure* rather
  than just fair.)
- **Market depth:** a trade tape and depth chart; recording fills as
  events instead of approximating book volume; iceberg and post-only
  orders; comparing maker rebates to LP fees.
- **Verification depth:** property-based tests (proptest) hammering the
  conservation identity and matching invariants under random order flow.

And if you want guided tours of what you've already learned, the tests are
exactly that: `tests/ledger.rs`, `tests/amm.rs`, `tests/orderbook.rs`,
`tests/consensus.rs` — thirty-one executable claims about everything these
fourteen lectures described.

## 6. The whole system on one page

```
                    you / dashboard / curl
                            │ HTTP (L13)
   ┌────────────────────────▼────────────────────────┐
   │ Node (one lock)                                 │
   │                                                 │
   │  Wallet (L11) ──builds──►  Mempool (L8)         │      gossip (L12)
   │  Simulator (L14) ─builds──►    │ validates      │◄──── peers ────►
   │                                ▼                │
   │  minting loop (L5) ──picks──► Block (L4)        │
   │        │ lottery: hash ≤ stake-weighted target  │
   │        ▼                                        │
   │  process_transactions (L8)  ← the protocol      │
   │        │  transfers (L7) · coinbase (L6)        │
   │        │  swaps/liquidity (L9) · orders (L10)   │
   │        ▼                                        │
   │  LedgerState: UTXOs + pool + shares + book      │
   │        = fold(transition, block log)  (L8)      │
   │                                                 │
   │  economics (L14): the view, never the state     │
   └─────────────────────────────────────────────────┘
              block log ⇄ disk, replay-validated (L12)
```

Fourteen lectures ago, "a machine for getting strangers to agree on a
ledger" was a slogan. Now every box in that diagram is code you have read.
The best final exam I can offer: pick a rule — any rule — break it in the
source, and predict which test fails and which node rejects whom. When
your predictions come true, you don't just know *about* blockchains
anymore. You know one.

*— end of the series —*
