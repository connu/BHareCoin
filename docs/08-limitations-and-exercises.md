# Lecture 8 — What's Broken on Purpose

*Code: all of it. This is the final exam, disguised as a reading list.*

A dangerous thing happens after building a system like this: it *works*, the
demo is convincing, and the temptation arises to believe it. So the last
lecture is a tour of every place where this chain and a production chain part
ways. Treat each item as a challenge: **find the hole in the code yourself
before reading my hint, then decide what fixing it would cost.**

The ordering is deliberate — from "quirk" to "fundamental open problem."

## 1. Delimiter-free hashing (quirk)

`calculateHash` and `getTransactionId` concatenate fields raw:
`"12" + "3abc"` equals `"123" + "abc"`. Two different objects, one hash. You
found this in week one. Production chains use canonical serialization — fixed
binary layouts (Bitcoin), RLP (Ethereum) — where every distinct object maps to
distinct bytes. **Fix difficulty: easy.** JSON-stringify an array of fields, or
length-prefix each one. A worthwhile evening: do it, then explain why every
node must upgrade *simultaneously* or the network splits. Congratulations, you
have discovered the hard fork.

## 2. No persistence (quirk with a lesson)

Chain and ledger live in memory; restart = genesis. The lesson hiding here:
because a node re-validates everything anyway, *its own disk is just a cache
of the network*. **Fix difficulty: easy** — serialize `chain` to a JSON file on
every accepted block; on boot, load and run it through
`validateChainAndBuildUnspent` (never trust your own disk either — files
corrupt, and "verify everything" is cheaper than special-casing). Notice the
wallet key, the one thing that is *not* re-derivable, is already the one
thing persisted.

## 3. No fees, no block limits, unbounded pool (economic hole)

Blockspace is free, so nothing rations it and nothing (beyond the 50-coin
subsidy) pays minters once you imagine subsidy ending. You met this three
lectures running: spam DoS (lecture 4, ex. 3), pool flooding (lecture 5,
ex. 3), the minter's missing incentive (lecture 2, ex. 3). Fees fix all three
with one mechanism — that convergence is the tell that fees are structural,
not a toll booth. **Fix difficulty: medium**, and the best single upgrade you
could build: allow `totalIn > totalOut`, let the coinbase claim the block's
fee surplus, cap block size, sort the pool by fee. Every piece touches
validation — write the new rules *first*, code second.

## 4. Stake checked at the tip, not at the fork point (real PoS hole)

`isValidNewBlock` checks `minterBalance` against the UTXO set *as of the
block's parent* — correct, and rebuilt correctly during `replaceChain`. But
think about what that means for old money: an address that was rich at block
50 and empty today can still mint a *competing* chain branching at block 50,
because on that branch, its wealth is real. Combine with the next item and
you get the **long-range attack**: buy a once-rich, now-worthless key,
regenerate history from its golden age. Production answers: checkpoints
("blocks before X are settled, full stop") and weak subjectivity (new nodes
bootstrap from a recent trusted state, not from genesis alone). **Fix
difficulty: a checkpoint constant is easy; the trust question it raises is
not.** Sit with the irony: the fix for "old stake attacks trustless history"
is a small, explicit dose of trust.

## 5. Nothing at stake (fundamental)

A lottery ticket costs nothing, so a rational minter mints on *every* fork —
why pick a horse when you can back all of them? Our code doesn't even frown at
it: run two nodes from the same wallet file and they'll happily extend
different tips with the same stake. PoW gets honesty for free (hashpower spent
on one fork is unavailable to another — physics enforces exclusivity); PoS
must *build* exclusivity out of penalties: deposits, slashing for
double-signing, finality votes. **Fix difficulty: hard — this is the actual
content of modern PoS research.** The exercise that teaches the shape of it:
design the *detection* half. A slashing proof is two signed block headers,
same height, same minter — write down what a node must store, what message
type carries the accusation, and what validation makes false accusations
impossible. (You'll find our blocks aren't even signed by their minter — the
staking hash proves the *lottery win*, not *authorship*. First gap to close.)

## 6. The 51% — sorry, the 34%-67%-51% problem (unfixable, by design)

Above some stake share, an attacker doesn't break rules — the rules *obey
them*. Every check in this codebase passes while they rewrite history, censor
transactions, or orphan every honest block; a majority attacker is
indistinguishable from the network being right. No code fixes this, here or in
Ethereum; the defenses are economic (acquiring the stake is expensive, and
victory destroys its value) and social (the community forks away, slashing the
attacker by human consensus). Understand this and you understand why
"blockchains are trustless" deserves its asterisk: the trust wasn't
eliminated, it was *diluted* — from one bank to a majority of stake.

## A closing word

Look back at what you actually learned, because it generalizes far beyond
cryptocurrency:

- **Verify, don't trust** — every stored value is a claim; recompute it.
  (You now do this reflexively; notice it next time you read *any* API code.)
- **State = fold(transition, log)** — the deepest idea here: databases,
  event sourcing, Raft, git — all the same shape as `validateChainAndBuildUnspent`.
- **Commit, then prove** — hashes can't contain themselves, ids can't contain
  their signatures; you met the pattern three times.
- **Make the invalid unrepresentable, and the valid expensive to fake** —
  types for your own bugs, validation for adversaries, economics for majorities.
- **Every boundary is a trust boundary** — socket, disk, localhost, even your
  own earlier code.

Where next, if the itch persists: implement fees (item 3) — it forces you
through every layer once more, alone, which is how you find out the lectures
worked. Then read the nine pages of Nakamoto's whitepaper and be pleasantly
shocked at how much of it you can now critique; then Ethereum's
Gasper/Casper-FFG notes for what industrial PoS actually takes; then, for
taste, the naivecoin tutorial this project descends from — to see the same
ideas at someone else's altitude.

It was a pleasure teaching you. Now go break your own chain — you built it,
you've earned it.
