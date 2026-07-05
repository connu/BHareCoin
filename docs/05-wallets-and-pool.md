# Lecture 5 — Wallets and the Transaction Pool

*Code: `src/wallet.ts`, `src/transactionPool.ts`.*

Lecture 4 defined what a valid transaction *is*. Two questions remain: how does
an honest participant *construct* one (the wallet), and where do transactions
*wait* for a block (the pool)? Both are short files; both hide ideas people get
wrong constantly.

## What a wallet is — and isn't

Delete the word "wallet" from your head and rebuild it. A wallet does **not**
contain coins. Coins live in the ledger — the unspent set replicated on every
node. A wallet contains exactly one thing: **a private key** (`wallets/*.key`,
64 hex chars, gitignored — peek at yours). Everything else is service around
that key:

- **identity**: derive the address (`getAddress` — just `d·G`, lecture 3),
- **accounting**: sum the ledger's notes payable to us (`getBalance`),
- **authoring**: assemble and sign transactions (`createTransaction`).

"Restoring a wallet from backup" means restoring a number. The 12-word seed
phrases of real wallets are exactly that number, encoded pronounceably.

## Building a payment: `createTransaction`

You have banknotes; notes only spend *whole*. So paying 10 from a 50-note
works like cash: hand over the 50, get 40 back. Follow the code:

1. **Find spendable notes** — ours, minus any we've already committed in
   pending pool transactions (the `spentInPool` filter; more below).
2. **Gather until covered** — greedily take notes until they sum ≥ amount.
   (Real wallets treat *coin selection* as a serious optimization problem —
   fees scale with input count, privacy leaks through note-linking. Greedy is
   honest and fine here.)
3. **Print outputs** — one note to the receiver; if we overshot, a **change
   note back to our own address**. Forgetting change is the classic beginner
   bug, and the conservation rule makes it *unforgiving*: with `in === out`
   enforced, a missing change output isn't lost money, it's an invalid
   transaction. (With fees, it *would be* lost money — people have burned
   fortunes exactly this way.)
4. **Commit, then prove** — compute the id over ins and outs, *then* sign the
   id into each txIn. The order is forced: the signature signs the id, so the
   id must exist first. Chicken-and-egg, third appearance.

Notice what `createTransaction` *cannot* do: spend anyone else's notes (no key),
inflate amounts (validators check conservation), or take back a payment once
gossiped (no undo protocol exists — the network only moves forward). The wallet
is powerful about *your* money and powerless about everything else. That
asymmetry is the design.

## The pool: a waiting room with rules

Between "signed" and "in a block" a transaction lives in the **pool**
(Bitcoin: *mempool*). Every node keeps its own; pools gossip and converge but
are never guaranteed identical — the pool is *opinion*, only blocks are *fact*.

`addTransaction` runs three gates before admitting anything:

1. structure + full validation against the current ledger (a pool tx must be
   includable in the next block *right now*),
2. duplicate-id rejection (gossip echoes the same tx back constantly — normal,
   drop silently),
3. **conflict rejection** (`conflictsWithPool`): if a pending tx already spends
   note X, another tx spending note X is refused, first-come-first-served.

Gate 3 is your first-class seat for watching a real **double-spend attempt**:
sign two transactions spending the same note — one paying a merchant, one
paying yourself — and release them. Each is *individually* perfectly valid
(same note, both signatures check out!). The pool's conflict rule means each
node keeps whichever it heard first… and different nodes may keep *different
ones*. Who settles it? The next block: whichever version gets minted consumes
the note, and `processTransactions`' duplicate scan plus the vanished note kill
the other everywhere. This is the precise sense in which "the blockchain solves
double-spending": not by preventing the attempt, but by making the network
converge on exactly one outcome. (It's also why merchants wait for
confirmations rather than trusting a tx *in the pool* — "zero-conf" trust is
exactly what a double-spender preys on.)

And `update(unspentTxOuts)` — called after every chain change — evicts pool
transactions whose input notes no longer exist (typically: just got spent by
the new block; occasionally: a reorg rewrote reality under them). The pool
constantly re-derives its validity from the ledger. Opinion defers to fact.

One more subtlety, back in the wallet: the `spentInPool` filter in
`createTransaction` exists so *you don't double-spend yourself*. Balance says
50; you send 10; the change note won't exist until a block confirms. Without
the filter, a second send in that window would reach for the same 50-note the
first send already committed — self-inflicted double-spend, bounced by gate 3.
With it, the wallet simply reports it cannot cover the amount until change
lands. Annoying and correct — a trade real wallets handle by *spending their
own unconfirmed change*, which you'll build in the exercises.

## Exercises

1. Two sends before a block lands: A(50-note) pays 10, then pays 10 again.
   Predict the second call's exact behavior and console output. Then confirm
   in a running node (stop minting first — UI toggle — so no block sneaks in).
2. Implement "spend unconfirmed change": let `createTransaction` treat outputs
   payable-to-us *inside pending pool transactions* as spendable, minus those
   consumed by the pool. What new failure appears if the pool tx providing
   your change is evicted by a reorg before both confirm? (This is why real
   wallets distinguish "confirmed" from "available" balance.)
3. The pool is unbounded — nothing stops a peer flooding a million valid dust
   transactions. Design (prose) the two cheapest defenses, and explain why
   both essentially require *fees* to work. (Notice how many problems keep
   converging on fees. That's not a coincidence; scarce blockspace needs a
   price.)
4. `Wallet` reads the key file once in its constructor and holds `privateKey`
   in memory for the process lifetime. Name one attack this exposes you to on
   a shared machine and one mitigation real wallets use (hint: your phone asks
   for it before every payment).
