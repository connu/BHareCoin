# Lecture 2 — Proof of Stake

*Code: `src/pos.ts`, plus `attemptToMintBlock`, `getDifficulty`, and the staking
checks inside `isValidNewBlock` in `src/blockchain.ts`.*

## The problem, stated honestly

At the end of your hands-on sessions we had a working chain with a fatal flaw:
**producing a block cost nothing.** Our fork-choice rule said "better chain
wins," and anyone could manufacture a better chain instantly, for free. History
was rewritable by whoever could call a function in a loop. "Longest chain wins"
meant "fastest liar wins."

Every real blockchain fixes this the same way, philosophically: make the right
to append **scarce**, so that rewriting history requires re-acquiring the scarce
thing for every block you replace.

- **Proof of Work** makes the scarce thing *energy*: you must burn electricity
  guessing hashes until you find a winning one. A deep rewrite means re-burning
  everything the whole honest network burned since, while it keeps burning.
- **Proof of Stake** makes the scarce thing *the currency itself*: the right to
  mint is a lottery whose tickets are your coins. A deep rewrite means owning a
  huge fraction of all coins — and (in serious designs) risking their
  confiscation if you're caught cheating.

An analogy I like: PoW is a singing contest where entry costs a dollar per
attempt — anyone can enter often by paying often. PoS is a shareholders'
meeting where votes are proportional to shares — no per-vote cost, but
influence requires ownership, and ownership of the very thing you'd be
devaluing by attacking it. That last clause is PoS's core bet: *the people
most able to attack the chain are the people with most to lose if it dies.*

## The lottery, one formula

Once per second, a minting node evaluates (`isBlockStakingValid` in `pos.ts`):

```
SHA256(previousHash + minterAddress + timestamp)
        ≤
2^256 × (balance + 1) / difficulty
```

Read the two sides separately.

**The left side is your ticket number.** SHA-256 output is, for all practical
purposes, a uniformly random 256-bit number — *but deterministic*. Look at what
goes in: the parent's hash (fixed by the chain), your address (fixed by your
identity), and the timestamp (advances once per second, and other nodes reject
blocks stamped outside a ±60s window — see the timestamp check in
`isValidNewBlock`). You cannot grind this. There is no nonce to spin, nothing
to brute-force. Each address gets exactly **one ticket per second per chain
tip**, and nobody — including you — knows whether a future second wins until it
arrives. Deterministic, yet unpredictable and ungrindable: that's the trick.

**The right side is the winning threshold.** A uniformly random number below
2^256 falls under `2^256 × p` with probability exactly `p`. So your chance of
winning any given second is:

```
p = (balance + 1) / difficulty        (capped at 1)
```

Twice the coins, twice the winning seconds — stake-proportional block
production, which is the definition of PoS. Expected wait for your next block:
`difficulty / (balance + 1)` seconds. That's the whole math. No elliptic
curves here, just "a random dart lands under a line whose height you control by
owning coins."

**Why `balance + 1`?** A pure `balance` formula has a bootstrap deadlock: with
zero coins in existence, probability is zero for everyone, so no block can ever
be minted, so no coinbase reward can ever create coins. The `+1` gives every
address one free phantom coin — enough to get a young network moving, after
which real balances dominate. This is an *educational* simplification. Real
chains bootstrap with a genesis premine (allocations hard-coded into the genesis
block) or a PoW phase. Ours starts from genuinely nothing, which is more fun to
watch.

## Difficulty: the thermostat

If lots of stake is playing, blocks come too fast; if stake leaves, too slow.
`getDifficulty` in `blockchain.ts` is a feedback controller: every 10 blocks,
compare the time the last 10 blocks actually took against the target
(10 blocks × 10 s). Took less than half the expected time? Double the
difficulty. More than double the expected time? Halve it. Otherwise leave it.

It's a crude thermostat — real chains adjust smoothly and continuously — but
the *shape* is identical to Bitcoin's: measure recent reality, nudge the target
so the future matches the goal. Watch it live: mint from a fresh genesis and
blocks fly (~1/second, because with `+1` phantom coin and difficulty 1 every
ticket wins), your balance snowballs, and then difficulty starts doubling every
10 blocks until it outpaces your balance and settles the network near one block
per 10 seconds. Exponential correction always catches linear growth.

One quirk you'll see: the *first* adjustment (at block 10) measures against the
genesis block, which is dated 2016. "Ten blocks in ten years — much too slow!"
— so difficulty stays put until block 20. Bitcoin's first adjustment window had
the same wrinkle. Hard-coded genesis timestamps have consequences.

## What validators must re-check (and why each check exists)

Winning the lottery is worthless unless *everyone else can verify you won it*.
Look at the last three checks in `isValidNewBlock`:

**The timestamp window** (`> parent − 60s`, `< now + 60s`). The timestamp is a
lottery input chosen by the minter — the *only* input they choose. Unbounded,
it's a grinding vector: try a million future timestamps, find one that wins,
stamp your block with it. The window shrinks that freedom to ~120 candidate
seconds. (Try the attack yourself: exercise 2.)

**The balance honesty check** (`minterBalance` must equal the ledger's answer
for `minterAddress`). The staking formula needs the minter's balance, and the
block *carries* the value used — but a block that gets to assert its own stake
is a block that claims a trillion coins. So validators recompute the balance
from their own UTXO set (lecture 4) and reject liars. Rule of thumb you now
know twice over (block hashes, now balances): **any value a block carries about
itself must be recomputable by strangers.**

**The staking inequality itself** — rerun the formula; the block's
`(previousHash, minterAddress, timestamp, minterBalance, difficulty)` either
satisfies it or doesn't. Deterministic, instant, no trust required.

## Fork choice under PoS: why "longest" died

`replaceChain` compares **cumulative difficulty** — the sum of every block's
difficulty — not length. Here's the attack that kills length: the network's
chain has 50 blocks minted at difficulty 512. You, a small staker, secretly
mint 60 blocks at difficulty 1 off an early ancestor (your tiny stake wins
easy-difficulty blocks quickly). Sixty is longer than fifty. Under
"longest wins," your junk chain erases the real one. Under cumulative
difficulty, the honest chain scores ~25,000+ against your 60. Difficulty is the
record of how much stake-weighted lottery pressure a chain represents; length
is just a count. *(Wrinkle to check your understanding: why can't you simply
mint your fake blocks at a claimed difficulty of 999999? Look at which check in
`isValidNewBlock` calls your bluff — you'd have to actually win that lottery.)*

## What our PoS does **not** solve

Be very clear about the gap between this and production PoS — it's a big gap,
and stating it precisely is half the education:

- **Nothing at stake.** A lottery attempt costs nothing, so a rational staker
  can mint on *every* fork simultaneously — there's no penalty for backing all
  horses, which slows convergence and helps attackers. Real PoS (post-merge
  Ethereum) makes validators lock a deposit and **slashes** (confiscates) it if
  they're caught signing two competing blocks. Cheating must burn money.
- **No finality.** Any suffix of our chain can in principle be reorged. Ethereum
  adds checkpoints that validators vote on; once finalized, reverting a
  checkpoint would slash a third of all staked ETH at once.
- **Long-range attacks.** Buy a key that held coins *years ago* (worthless now,
  cheap to buy), and re-mint an alternate history from that point — old stake
  is free stake. Production chains handle this with checkpoints and "weak
  subjectivity" (new nodes must trust a recent checkpoint from outside the
  protocol).
- **Rich get richer, deterministically.** Stake-proportional rewards compound.
  Real designs at least randomize via committees, randomness beacons (RANDAO),
  and separate proposers from attesters.

## Exercises

1. Compute it: with difficulty 200 and a balance of 19 coins, what's your
   expected wait for the next block? What if you buy 180 more coins?
2. Write a 20-line script that imports `isBlockStakingValid` and, for a given
   `previousHash`/address/balance/difficulty, scans the next 10,000 future
   timestamps for winners. You've just built a grinding attack. Now explain
   exactly how the two-sided timestamp window in `isValidNewBlock` limits the
   damage — and what an attacker with a fast clock and patience can still do.
3. `attemptToMintBlock` reads the pool and stuffs *every* pending transaction
   into the block, unpaid. Real minters choose by fee. Sketch (prose, no code)
   what changes when you add fees: where does the fee live in a UTXO
   transaction (hint: relax the in = out rule), and which validation in
   `transaction.ts` must change so fees are *collected* rather than destroyed?
4. Hard one, worth a coffee: our staking hash commits to `previousHash`, so a
   fork's lottery is entirely different from the main chain's. Suppose it
   committed only to `index` instead. Find the attack. (Hint: could one lucky
   timestamp be reused across many competing forks at the same height?)
