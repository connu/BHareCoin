# Lecture 4 — Transactions and the UTXO Model

*Code: `src/transaction.ts` — the heart of the system, and its biggest file.*

Until now "data" was a string. Money needs structure: who paid whom, verifiable
by strangers, impossible to forge or double-spend. This lecture is where the
blockchain becomes a *ledger*.

## Two ways to model money

**Accounts** (Ethereum, your bank): a table of `address → balance`. A payment
is "subtract here, add there." Intuitive, compact — but a mutable table needs
careful guarding against replays (what stops someone re-submitting your "pay
Bob 10" message ten times? Ethereum needs per-account nonces for exactly this).

**UTXO — Unspent Transaction Outputs** (Bitcoin, and us): there are no
balances, anywhere. There are only **outputs** — think *banknotes*, each
printed with an amount and the address it's payable to. A transaction feeds
whole notes in (killing them forever) and prints fresh notes out. Your
"balance" is a derived fact: the sum of live notes payable to you. Check
`getBalance` — it's a filter and a sum over the note pile, nothing more.

The note pile is the `UnspentTxOut[]` set that `Blockchain` carries. Every
note remembers where it was printed: `(txOutId, txOutIndex)` — "output #1 of
transaction `a3f9…`" — which is exactly how transactions will point at the
notes they spend.

Why prefer UTXO for a teaching chain? Because the double-spend rule becomes
*physical*: a note is in the pile or it isn't. Spending removes it; spending it
again fails because there's nothing left to point at. No nonces, no account
state machine — the ledger's integrity reduces to set membership.

## Anatomy of a transaction

```
Transaction
  id        SHA-256 fingerprint of the ins and outs (not the signatures!)
  txIns[]   claims: "I spend note (txOutId, txOutIndex); here is my signature"
  txOuts[]  new notes: "amount X, payable to address A"
```

Walk through the id first (`getTransactionId`). It hashes what is spent and
where it goes — and **excludes the signatures**. You've seen this movie: a
block's hash can't include itself; a transaction's id can't include the
signatures, because the signatures *sign the id*. Chicken-and-egg, resolved the
same way: commit to everything except the proof, then prove.

That exclusion has a lovely side effect worth knowing about: since signatures
aren't part of the id, nobody can change a transaction's id by fiddling with
signature encoding. Bitcoin originally *did* mix signatures into the txid —
"transaction malleability" — and exchanges discovered that a tweaked-but-valid
duplicate of their withdrawal could confuse their accounting. A large part of
the SegWit upgrade was moving signatures out of the id. We got it right by
accident of simplicity; savor that.

Now the signature (see `signTxIn`'s caller in `wallet.ts`, and the verify side
in `validateTransaction`): each txIn carries a signature *over the transaction
id*, and it must verify against **the address printed on the note being
spent**. Read that twice — it's the whole ownership model:

> The note says "payable to address A." The spender signs the transaction id.
> If the signature verifies against A, the spender holds A's private key.
> Nobody else can produce that signature; and the signature authorizes only
> *this exact transaction* — different outputs would mean a different id,
> which the old signature won't match.

## Conservation: where coins come from

`validateTransaction` enforces `sum(inputs) == sum(outputs)`. Ordinary
transactions can *move* value, never create it. The single exception is the
**coinbase transaction** (`getCoinbaseTransaction`) — the first transaction of
every block, minting exactly `COINBASE_AMOUNT = 50` new coins to the minter,
with a fake input pointing at nothing. It's the reward that pays for lottery
participation, and the *only* faucet of new money; the money supply is
therefore an auditable consequence of chain length. Its fake input carries the
block height as `txOutIndex` — a subtle trick worth pausing on: without it,
every "50 to Alice" coinbase would hash to the same id, colliding in the note
pile. Height makes each coinbase unique. (Bitcoin learned this the hard way —
two early identical coinbases overwrote each other; see BIP-34.)

## The gauntlet: validating a block's transactions

`processTransactions` is the only path by which transactions touch the ledger,
and it runs the full gauntlet (`validateBlockTransactions`):

1. **Structure** — every field type-checked; this data arrived as JSON from a
   stranger (`isValidTransactionStructure`).
2. **Coinbase discipline** — exactly one, first position, exactly 50, height in
   its fake input (`validateCoinbaseTransaction`).
3. **No duplicate txIns across the whole block** (`hasDuplicateTxIns`) — two
   transactions in one block can't spend the same note, and one transaction
   can't list the same note twice. The classic beginner hole: validate each
   transaction alone and each looks fine; the *pair* is a double-spend.
4. Per transaction (`validateTransaction`): the id recomputes correctly (ids
   are claims! recompute them — same mantra as block hashes); every referenced
   note **exists in the current unspent set** (double-spends across history die
   right here — the note was already removed); every signature verifies against
   the referenced note's address; amounts are positive integers; in equals out.

Only then does `processTransactions` update the ledger — remove consumed notes,
add fresh ones — and hand back the *new* unspent set. Note the shape: it
returns a new array rather than mutating, so a failed block leaves no
half-applied ledger behind. This is a **state transition function**:
`newState = apply(oldState, block)`, and a chain is just a fold of this
function over blocks starting from genesis — which is *literally* what
`validateChainAndBuildUnspent` in `blockchain.ts` does when a foreign chain
arrives. That one sentence — *a blockchain is a fold of a validated state
transition over an append-only log* — is the most transferable idea in this
whole project.

## What attacks does this stop? An honest scorecard

| Attack | Stopped by |
|---|---|
| Spend someone else's note | signature vs. note's address |
| Alter a payment after signing | id recomputation + signature binds the id |
| Spend the same note twice in history | note removed from unspent set |
| Spend the same note twice in one block | duplicate-txIn scan |
| Print money in a normal tx | in = out conservation |
| Print extra in a coinbase | exact-50 rule |
| Replay an old tx verbatim | its notes are already gone |

Still standing (deliberately): **no fees** (nothing prioritizes pool
transactions or pays minters beyond subsidy), **integer-only amounts** (real
chains use smallest-unit integers too — floats and money must never meet — but
we lack sub-coin denominations), and the delimiter-free hashing you already
know about from lecture 1.

## Exercises

1. Trace on paper: Alice has one 50-coin note and sends Bob 10 (wallet returns
   40 change — lecture 5). Write the exact `UnspentTxOut` set before and after
   the block, with `(txOutId, txOutIndex)` bookkeeping.
2. `validateTransaction` checks `totalIn === totalOut`. Suppose it checked
   `totalOut <= totalIn` instead. Trace what happens to the difference. Is
   this a bug, a burn, or — combined with a change to
   `validateCoinbaseTransaction` — the standard mechanism for fees?
3. Find the DoS: nothing bounds `txIns`/`txOuts` counts or the number of pool
   transactions a block may include. Describe how a hostile (but
   rule-following!) participant bloats validation cost for everyone. What two
   constants would you add, and where would they be enforced?
4. Deep one: the unspent set is *derived* — any node can rebuild it from the
   chain. So why does `Blockchain` bother caching it instead of recomputing on
   demand? And what invariant between `this.chain` and `this.unspentTxOuts`
   must every mutation preserve? Find each mutation site and check it.
