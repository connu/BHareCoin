# Lecture 8 — The ledger state machine (`ledger.rs`, `mempool.rs`)

If you remember one lecture from this series, make it this one. `ledger.rs`
contains the idea that organizes every blockchain ever built:

> **State = fold(transition, block log).**
>
> The current state of the world is nothing but the result of applying one
> pure transition function to every transaction in every block, in order,
> starting from empty.

Once you see the system this way, everything else falls into place: syncing
a chain is *replaying* it; validating a block is *test-driving* the
transition; persistence only needs to save the log, because state is
derivable. Let's look at the machinery.

## 1. The state

```rust
pub struct LedgerState {
    pub unspent_tx_outs: Vec<UnspentTxOut>,  // every live coin (Lecture 7)
    pub pool: Pool,                          // the AMM's reserves (Lecture 9)
    pub lp_shares: LpShares,                 // who owns the pool (Lecture 9)
    pub book: OrderBook,                     // resting limit orders (Lecture 10)
}
```

This is *everything* the network agrees on. Note what's absent: no
balances (derived from UTXOs), no prices (derived from reserves), no
analytics. Only the facts.

A Rust detail with consensus weight: `LpShares` is a `BTreeMap`, not a
`HashMap`. BTreeMaps iterate in sorted key order — deterministic. HashMap
iteration order is deliberately randomized per process, and any consensus
computation that iterated a HashMap could differ across nodes. *Consensus
state must never depend on hash order.*

## 2. Validate, then apply — dispatching on kind

Two functions form the per-transaction core. First the gate:

```rust
pub fn validate_standalone_transaction(tx: &Transaction, state: &LedgerState)
    -> Result<(), TxError>
{
    if get_transaction_id(tx) != tx.id {
        return Err(TxError::IdMismatch);   // binds parameters to signatures — Lecture 7 §3
    }
    match &tx.kind {
        TxKind::Transfer         => validate_transfer(tx, &state.unspent_tx_outs),
        TxKind::Issue            => validate_issue(tx, state),
        TxKind::Swap { .. }      => validate_swap(tx, &state.unspent_tx_outs, &state.pool),
        TxKind::AddLiquidity { .. }    => validate_add_liquidity(...),
        TxKind::RemoveLiquidity { .. } => validate_remove_liquidity(...),
        TxKind::PlaceOrder { .. }      => validate_place_order(tx, &state.unspent_tx_outs),
        TxKind::CancelOrder { .. }     => validate_cancel_order(...),
    }
}
```

Every kind gets its own validator, and the `match` is exhaustive — add an
eighth `TxKind` and this function won't compile until you decide how to
validate it. (The market validators are Lectures 9 and 10; `validate_issue`
lives right here in `ledger.rs`, enforcing the 1,000,000 TOKEN cap against
`get_token_supply` — which counts wallet tokens **plus** tokens locked in
the pool **plus** tokens escrowed in sell orders. Locked value still
exists; forget it and the cap leaks.)

Then the crank:

```rust
pub fn apply_transaction(tx: &Transaction, state: &LedgerState) -> LedgerState
```

Read its signature like a sentence: *takes a reference to the old state,
returns a brand-new state.* It never mutates the input. Inside, for every
kind: remove the consumed coins from the UTXO set, add the transaction's
signed outputs as new coins; and for typed kinds, additionally update the
pool / shares / book and append any **protocol-derived outputs** (a swap's
proceeds, an order fill's payout — Lectures 9–10 explain these).

## 3. The block-level transition

```rust
pub fn process_transactions(
    transactions: &[Transaction],
    start_state: &LedgerState,
    block_index: u64,
) -> Result<LedgerState, TxError> {
    let Some((coinbase, rest)) = transactions.split_first() else {
        return Err(TxError::EmptyBlock);
    };
    check_duplicate_tx_ins(transactions)?;
    let mut state = start_state.clone();
    let mut total_fees = 0u64;
    for tx in rest {
        validate_standalone_transaction(tx, &state)?;
        total_fees += get_transaction_fee(tx, &state.unspent_tx_outs);
        state = apply_transaction(tx, &state);
    }
    validate_coinbase_transaction(coinbase, block_index, total_fees)?;
    Ok(apply_transaction(coinbase, &state))
}
```

Twenty lines that *are* the protocol. Study three design decisions:

**Transactions are validated against the running state.** Each `tx` is
checked against `state` *after* all previous transactions in the block have
been applied. So the second swap in a block sees the price the first swap
left behind; a coin created by tx 3 can be spent by tx 7 of the same block.
In-block **ordering matters** — and whoever chooses the order (the minter,
Lecture 5) holds real economic power. The comment marks it plainly: "this
ordering is where MEV would live."

**The coinbase is validated last, applied last.** Its required amount is
`reward + total_fees`, and the fees aren't known until every other
transaction has been processed. Order of code follows order of economics.

**Failure is total.** One bad transaction and the function returns `Err` —
and here Rust's purity pays off: because we mutated only our local clone,
*the caller's state is untouched by construction*. The module header
spells out the contrast: failure can't half-mutate anything "by
construction, not by discipline." In an imperative implementation, this
guarantee is a code-review promise; here it's a type-system fact.

### Replay = sync = load

Because the transition is pure and total, `blockchain.rs` uses the same
function everywhere a chain must be checked:

```rust
fn validate_chain_and_build_state(chain: &[Block]) -> Result<LedgerState, BlockError> {
    // genesis must match the hard-coded block exactly, then:
    let mut state = LedgerState::default();
    for window in chain.windows(2) {
        let [previous, block] = window else { unreachable!() };
        is_valid_new_block(block, previous, &state)?;
        state = process_transactions(&block.data, &state, block.index)?;
    }
    Ok(state)
}
```

A peer sends a full chain? Replay it. Load your own saved file? Replay it —
`storage.rs` explicitly refuses to trust its own disk. A second node
joining the network reconstructs the identical UTXO set, pool, and order
book from the log alone. State is a *cache of history*, nothing more.

## 4. The conservation identity: the invariant that audits everything

Now we can state the whole-system law that this codebase checks in its
tests and that you can verify live against the API:

> **Total COIN in existence = coins in wallets (UTXO set)
> + coins locked in the AMM pool
> + coins escrowed in resting buy orders
> = cumulative block subsidy (`get_cumulative_reward(height)`).**

And likewise for TOKEN: wallets + pool reserve + sell-order escrow = total
ever issued (≤ 1,000,000).

Why does this hold? Trace every rule we've met: transfers conserve per
asset (minus COIN fees — which reappear in the coinbase, so *block-wide*
COIN is conserved except for the subsidy); swaps move value between wallet
and pool; orders move value between wallet and escrow; fills move it
between escrows and wallets. Every operation *relocates* value among the
three pots. Only the coinbase creates COIN, in exactly the amount the
Lecture 6 schedule dictates.

This identity is the system's audit. If any module had a rounding leak, a
duplicated payout, or a forgotten escrow refund, the identity would break —
which is why every order-book test asserts it, and why the live run
verified `totalSupply` matched the subsidy *exactly* (3,125 COIN at height
75, halving included). When you build systems that move value, find your
conservation law and assert it everywhere.

## 5. The mempool: the waiting room (`mempool.rs`)

Transactions don't teleport into blocks. Between "user submits" and "minter
includes" they wait in each node's **mempool** — sixty lines, three rules:

**Admission.** `add_transaction` runs the *full* `validate_standalone_
transaction` against current state — a transaction must be includable in
the next block *right now* — and rejects anything that spends a coin some
pooled transaction already spends (`conflicts_with_pool`: first come, first
served; the double-spend defense at the gossip layer). A duplicate id
returns `Ok(false)` — "seen it," not an error — because during gossip the
same transaction arrives from several peers, and that's normal.

**Revalidation.** The subtle one:

```rust
/// After the chain changes, drop pool txs that are no longer valid against
/// the new state — inputs spent, or (for AMM/book txs) prices moved out of range.
pub fn update(&mut self, state: &LedgerState) {
    self.transactions.retain(|tx| validate_standalone_transaction(tx, state).is_ok());
}
```

Every new block changes the world: it spends coins pending transactions
wanted, moves the AMM price out of a pending swap's slippage bound, fills
the order a pending cancel targets. So on *every* chain change,
`Blockchain::add_block` and `replace_chain` call `mempool.update(...)`, and
anything stale silently evaporates. Validity is not a property of a
transaction — it's a property of a transaction *against a state*.

## 6. The picture so far

```
   transactions ──► mempool ──► minter picks & orders ──► block
                                                            │
        every node, independently:                          ▼
        state' = process_transactions(block.data, state) ── ok? adopt : drop
```

One pure function, run by everyone, on the same log — that is how ten
thousand strangers agree on who owns what, down to the last integer.

The next two lectures open the two most interesting validators the
dispatcher calls: the markets.

→ [Lecture 9: The AMM](09-the-amm.md)
