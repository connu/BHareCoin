# Lecture 5 — Proof of Stake (`pos.rs`, `blockchain.rs`)

`src/pos.rs` is forty lines, and one of them is the entire consensus
mechanism. This lecture explains that line until it feels obvious, then
covers the difficulty "thermostat" and the minting loop that uses it.

## 1. The problem, restated

Every ~10 seconds, the network must choose **one** participant to write the
next block. The selection must be:

- **Decentralized** — no coordinator doing the choosing.
- **Verifiable** — everyone can check the winner really won.
- **Un-gameable** — you can't try millions of times a second until you win.
- **Sybil-resistant** — creating 1,000 fake identities must not give you
  1,000 extra chances. (Identities are free here — Lecture 3 — so
  "one node one vote" would be trivially exploitable.)

Proof of *Work* solves this by making each lottery ticket cost electricity.
Proof of *Stake* makes each ticket cost **ownership**: your chance of
winning is proportional to how many coins you hold. Fake identities don't
help — splitting 100 coins across 1,000 wallets still totals 100 tickets.

## 2. The lottery, one line

```rust
pub fn is_block_staking_valid(
    previous_hash: &str,
    minter_address: &str,
    timestamp: i64,
    minter_balance: u64,
    difficulty: u64,
) -> bool {
    if difficulty < 1 { return false; }
    let target = (U512::one() << 256) * U512::from(minter_balance + 1) / U512::from(difficulty);
    let staking_hash_hex = sha256_hex(&format!("{previous_hash}{minter_address}{timestamp}"));
    let staking_hash = U512::from_big_endian(&hex::decode(staking_hash_hex).expect("sha256 output is hex"));
    staking_hash <= target
}
```

In math:

```
SHA256(previousHash + address + timestamp)  ≤  2²⁵⁶ × (balance + 1) / difficulty
```

You win the right to mint if that inequality holds. Let's take it apart.

### The left side: your ticket number

Hash three things together: the previous block's hash, your address, and
the current timestamp. By the avalanche property (Lecture 3), the result is
effectively a **uniform random number between 0 and 2²⁵⁶**. But — crucially
— it's *deterministic* randomness: anyone can recompute your ticket and
check it. That's the verifiability.

Now the un-gameability. Look at what feeds the hash:

- `previous_hash` — fixed; you don't control the past.
- `minter_address` — fixed; it's your identity (and your balance is
  attached to it, so switching addresses means abandoning your stake).
- `timestamp` — your **only** free variable, and Lecture 4's validation
  clamps it to a ±60-second window of real time.

So you get essentially **one fresh ticket per second**. No grinding
through billions of attempts. Compare Proof of Work, where the block
carries a free-spinning `nonce` field exactly so miners *can* grind — PoS
deliberately removes the crank handle.

### The right side: the target — how many ticket numbers win

A random 256-bit number is ≤ some target T with probability T / 2²⁵⁶. So:

```
P(win, per second) = (balance + 1) / difficulty
```

Twice the balance, twice the winning probability. That's "stake" as
weight, in one line. And `difficulty` divides the target: the higher it
is, the rarer wins are across the whole network — that's the knob the
thermostat (below) turns.

**Why `balance + 1`?** A bootstrap kindness, honestly labeled in the
comments: at genesis, *nobody has any coins* — with weight = balance, no
one could ever win, and no coins could ever come into existence. The +1
gives even a coinless node a sliver of probability. Educational chains get
to do this; real chains solve bootstrap with pre-sales or airdrops.

### Why 512-bit integers?

`2²⁵⁶ × (balance + 1)` doesn't fit in 256 bits, let alone 64. The
TypeScript original leaned on JavaScript's arbitrary-precision `BigInt`;
Rust makes you *declare* the width — `U512` from the `primitive-types`
crate. Nothing overflows, nothing floats, every node computes bit-identical
results. This is the codebase's "integer-only consensus" rule at its most
visible.

### One more check, back in `blockchain.rs`

The lottery uses `minter_balance` — as **claimed in the block**. What stops
a minter claiming a trillion? Lecture 4's check 5:

```rust
if get_balance(&new_block.minter_address, &state.unspent_tx_outs, Asset::Coin)
    != new_block.minter_balance
{
    return Err(BlockError::BadMinterBalance);
}
```

Every validator recomputes the minter's real balance from its own copy of
the ledger. Claim what you like; the network checks the books. (Note the
subtlety: your stake is your *spendable COIN balance* — coins you've locked
in the AMM pool or order-book escrow don't count toward minting odds.)

### The rich get richer?

Yes — and see it clearly: minters earn block rewards, rewards raise their
balance, higher balance means more lottery wins. Proof of Stake has a
built-in compounding tendency that real networks temper with delegation and
slashing. In this laboratory it's left visible on purpose: watch the
dashboard's Gini coefficient (Lecture 14) and you can *measure* it.

## 3. The difficulty thermostat

Block production should tick along at roughly one block per 10 seconds:

```rust
pub const BLOCK_GENERATION_INTERVAL: i64 = 10;      // target seconds between blocks
pub const DIFFICULTY_ADJUSTMENT_INTERVAL: u64 = 10; // blocks between adjustments
```

But the win rate depends on how much stake is actively minting, which
changes constantly. So every 10 blocks, `get_difficulty` (in
`blockchain.rs`) compares expected time against actual:

```rust
let time_expected = BLOCK_GENERATION_INTERVAL * DIFFICULTY_ADJUSTMENT_INTERVAL as i64; // 100s
let time_taken = latest.timestamp - previous_adjustment.timestamp;
if time_taken < time_expected / 2 {
    previous_adjustment.difficulty * 2          // too fast → double difficulty
} else if time_taken > time_expected * 2 {
    (previous_adjustment.difficulty / 2).max(1) // too slow → halve it (never below 1)
} else {
    previous_adjustment.difficulty              // close enough → leave it
}
```

The last 10 blocks should have taken ~100 seconds. Under 50? Blocks are
coming too fast — double the difficulty (halving everyone's win
probability). Over 200? Halve it. A bang-bang thermostat: crude, but
self-correcting within a couple of adjustment periods, and — critically —
computed identically by every node from on-chain data alone. Difficulty is
not a policy anyone sets; it's a pure function of chain history.

Notice this also explains why fork choice (Lecture 12) will use *cumulative
difficulty* rather than chain length: difficulty measures how much
stake-weighted rarity a chain represents. Length can be faked with easy
blocks; total difficulty cannot.

## 4. Minting: playing the lottery

`attempt_to_mint_block` in `blockchain.rs` is called once per second by the
node's main loop (Lecture 13). Its logic:

1. Gather the ingredients — previous hash, my address, my *actual* balance,
   current difficulty, current timestamp.
2. Call `is_block_staking_valid(...)`. Usually it returns `false`; we
   simply try again next second. This is why it's called *minting* — no
   furnace of computation, just a once-a-second scratch card.
3. **If we won:** build the block. And here is a detail worth dwelling on:

```rust
// Build the block by applying pool transactions to a simulated state
// in order, keeping only those that stay valid as prices/balances move
let mut sim_state = self.state.clone();
let mut included: Vec<Transaction> = Vec::new();
let mut total_fees = 0u64;
for tx in mempool.transactions() {
    if validate_standalone_transaction(tx, &sim_state).is_err() { continue; }
    total_fees += get_transaction_fee(tx, &sim_state.unspent_tx_outs);
    included.push(tx.clone());
    sim_state = apply_transaction(tx, &sim_state);
}
```

The minter doesn't just dump the mempool into a block. Transactions
*interact*: two might spend the same coin; an AMM trade changes the price
that the next trade validates against. So the minter **simulates**:
starting from current state, it applies candidates one by one, keeping only
those still valid *given everything already included*. The block it
produces is therefore guaranteed to pass every other node's
`process_transactions` — the code even asserts this
(`expect("a locally minted block is always valid")`).

4. Prepend the coinbase transaction paying ourselves `reward + fees`
   (Lectures 6–7), hash everything, and hand the block to `add_block` — our
   own block passes through **the same validation as a stranger's**. No
   trusted path, not even for ourselves.

### A quiet aside: MEV lives here

The minter chooses the *order* of transactions in the block, and in a world
with on-chain markets, ordering is worth money — front-running a big AMM
trade, for instance. The comments flag this loop as "where MEV would live"
(Maximal Extractable Value, a serious topic on real chains). This minter is
honest and just takes mempool order; the *power* is what you should notice.

## 5. What's still missing

We can now say who writes each block and prove they were entitled to. Next
question: those brand-new coins the coinbase pays the minter — how many,
and forever? That's monetary policy, and it's the shortest, most
consequential file in the project.

→ [Lecture 6: Monetary policy](06-monetary-policy.md)
