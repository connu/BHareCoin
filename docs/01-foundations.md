# Lecture 1 — Foundations, Revisited

*Code: `src/block.ts`, the validation functions and `Blockchain` class in
`src/blockchain.ts`.*

You built these pieces yourself, so this lecture is short — but the code has
since grown PoS fields and transactions, so let's re-anchor the fundamentals in
their final form, and collect the insights from our live sessions in one place.

## What a blockchain actually is

Strip away the mythology and a blockchain is a very specific data structure with
a very specific social goal:

> **A list of records that strangers can append to, such that everyone ends up
> agreeing on the same list, and nobody — not even the participants — can
> quietly rewrite the past.**

Every design decision in this codebase serves that one sentence. When you're
confused about why something exists, come back to it.

## The block, final form

```
Block {
  index           height in the chain (0 = genesis)
  hash            SHA-256 fingerprint of everything below
  previousHash    the parent block's hash — this makes it a *chain*
  timestamp       unix seconds; feeds the PoS lottery, so it is validated
  data            a list of Transactions (lecture 4)
  difficulty      how hard the PoS lottery was for this block (lecture 2)
  minterBalance   the stake the minter claimed to hold (lecture 2)
  minterAddress   who minted it and collects the reward
}
```

Three ideas you discovered yourself, worth engraving:

**1. The hash cannot include itself.** `hash = SHA256(all other fields)`. If the
hash were an input to its own computation you'd need the answer before you could
compute the answer. This chicken-and-egg rule reappears with transaction ids
(which can't include the signatures that sign them) — watch for it in lecture 4.

**2. The stored hash is a claim, not a protection.** Anyone can write any hash
into a block they hand you. Security comes from every node *recomputing* the
hash and comparing. You proved this in our tampering demo: change a block's data,
keep its stored hash, and every `previousHash` link in the chain still matches —
only recomputation catches the forgery. Verify, don't trust.

**3. The avalanche effect is what makes tampering detectable.** Change one
character of input and SHA-256 flips about half its output bits, unpredictably.
There is no "close" in hash space. That's why a fingerprint mismatch is a
binary, unarguable verdict.

## The chain of custody

Each block's `previousHash` is stamped into its child, which is stamped into
*its* child, and so on. Editing block *N* changes its hash, which breaks block
*N+1*'s `previousHash`, whose fix changes *its* hash, breaking *N+2*... To alter
one old record you must re-create every block after it. Lecture 2 is about
making that re-creation expensive.

The genesis block (index 0) is the one block nobody validates — it's the axiom
everything else is validated *against*, hard-coded identically in every node
(`genesisBlock` in `blockchain.ts`). Two nodes with different genesis blocks
aren't disagreeing; they're on different blockchains entirely.

## Validation: shape versus truth

`isValidNewBlock(newBlock, previousBlock, unspentTxOuts)` in `blockchain.ts` now
performs seven checks. The three you designed are still the spine:

1. **index** is parent's + 1 — no splicing or replaying,
2. **previousHash** equals the parent's real hash — no grafting onto fake history,
3. **recomputed hash** equals the claimed hash — no content forgery.

The new arrivals (structure checks, the timestamp window, the minter-balance
check, the staking check) are explained in lectures 2 and 4. Note the pattern:
cheap checks run first, expensive ones last, and *foreign data never touches
state until every check passes.* The only ways into the chain are
`addBlock` (one validated block) and `replaceChain` (a whole re-validated,
re-played chain) — both front doors, no side doors.

## Fork choice: giving up on "who came first"

Two valid chains can exist at once — validation alone cannot pick a winner,
because cryptography proves internal consistency, never precedence. There is no
clock on the internet everyone trusts. So we replace "who was first?" — an
unanswerable question — with a deterministic rule every node applies alone, no
voting: **the chain with the most cumulative difficulty wins**
(`replaceChain` in `blockchain.ts`).

You saw the naive version, "longest chain wins", get us robbed in the reorg
demo: a rival made 3 blocks *for free* and erased our transaction history.
Length is only meaningful when blocks are costly. That is the cliffhanger
lecture 2 resolves.

One consequence to sit with: when a better chain arrives, blocks at the tip of
the old chain — and the transactions inside them — simply *vanish*. That's a
**reorg**. It's why "the blockchain is immutable" is folklore, not fact: the
truth is "immutable *in proportion to how deep the record is buried*." Exchanges
wait for six confirmations because a 6-deep rewrite requires outpacing the whole
honest network for six blocks.

## Exercises

1. In `main.ts`-style scratch code, construct a chain of three blocks where
   block 2's `minterBalance` is inflated by 1. Which specific check in
   `isValidNewBlock` catches it, and *why must that check consult
   `unspentTxOuts`* rather than just the block?
2. `replaceChain` copies the incoming array (`[...newChain]`) before storing it.
   Explain the attack (or accident) this prevents. What could a caller do if we
   stored their reference directly?
3. The hash input concatenates fields with no delimiters
   (`calculateHash` in `block.ts`). Construct — on paper — two *different*
   blocks with the same hash input. Why does this matter less for blocks than
   it would for transactions? (Hint: who controls a block's fields, and what
   must already be true for the block to be accepted?)
