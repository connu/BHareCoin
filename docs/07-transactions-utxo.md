# Lecture 7 — Transactions and the UTXO model (`transaction.rs`)

This is the pivotal lecture. `src/transaction.rs` defines what it *means* to
own and spend money on this chain, and its model — the UTXO model — is the
part of blockchain design that most surprises newcomers. Go slowly here;
Lectures 8–11 all stand on this one.

## 1. Two ways to keep a ledger

**The account model** (banks, Ethereum): the ledger is a table of balances.
"Alice: 100." A payment subtracts here, adds there. Intuitive.

**The UTXO model** (Bitcoin, and this project): there are no balances in
the ledger *at all*. The ledger is a set of **coins** — discrete lumps of
value, each tagged with an owner. A payment **consumes** whole coins and
**creates** new ones. Your "balance" is a derived quantity: the sum of the
coins tagged with your address.

UTXO stands for **Unspent Transaction Output** — every coin is the output
of some earlier transaction, not yet used up. Think physical cash: a wallet
holds a £10 and a £5 note. To pay £12, you can't tear notes — you hand over
both (£15) and receive £3 in **change**. Exactly this:

```rust
pub struct UnspentTxOut {
    pub tx_out_id: String,     // which transaction created this coin...
    pub tx_out_index: u64,     // ...and which of its outputs this is
    pub address: String,       // who owns it
    pub amount: u64,           // how much it's worth
    pub asset_id: Asset,       // COIN or TOKEN — every coin is one asset
}
```

A coin's identity is `(tx_out_id, tx_out_index)`: "output #1 of transaction
`a3f9...`". The whole ledger state, in this model, is *the set of coins
that currently exist* — the UTXO set.

Why prefer this over accounts? A taste of the reasons: validation is
beautifully local (a transaction names exactly which coins it consumes —
double-spending becomes "tried to consume a coin that isn't in the set,"
no per-account nonce bookkeeping needed); transactions that touch different
coins can't interfere; and the whole state is a simple set you can fold up
from history. The cost is the change-making dance, which Lecture 11's
wallet automates.

## 2. The transaction

```rust
pub struct Transaction {
    pub id: String,
    pub tx_ins: Vec<TxIn>,     // the coins being consumed
    pub tx_outs: Vec<TxOut>,   // the coins being created
    pub kind: TxKind,          // what KIND of operation this is
}

pub struct TxIn {
    pub tx_out_id: String,     // points at the coin being spent...
    pub tx_out_index: u64,
    pub signature: String,     // ...and proves the owner agreed
}

pub struct TxOut {
    pub address: String,       // new owner
    pub amount: u64,
    pub asset_id: Asset,
}
```

Alice (owning a 50-COIN coin) pays Bob 30:

```
inputs:  [ that 50-COIN coin, signed by Alice ]
outputs: [ 30 COIN → Bob,  19 COIN → Alice (change) ]
```

30 + 19 = 49, not 50 — the missing 1 COIN is deliberately left unclaimed,
and that gap **is the fee**:

```rust
/// Only ordinary transfers pay a fee (COIN in − COIN out).
pub fn get_transaction_fee(tx: &Transaction, utxos: &[UnspentTxOut]) -> u64 {
    if tx.kind != TxKind::Transfer { return 0; }
    net_input(tx, utxos, Asset::Coin).unwrap_or(0)
}
```

There is no fee *field*. The fee is whatever COIN the inputs contain beyond
what the outputs claim; the minter's coinbase scoops it up. Elegant — and
it makes fee-forgery structurally impossible.

## 3. The id: commit, then prove

```rust
pub fn get_transaction_id(tx: &Transaction) -> String {
    // SHA-256 over: every input's (tx_out_id, index) +
    //               every output's (address, amount, asset) +
    //               the serialized kind (operation + parameters)
    // ...but NOT the signatures.
}
```

The id is a hash committing to *what is spent, where it goes, which assets,
and what operation with what parameters*. Then each input's signature signs
**the id**. Consequences worth sitting with:

- **Tamper anything, break everything.** Change one output's amount → the
  id changes → every signature (which signed the old id) fails. A
  transaction is take-it-or-leave-it, atomically.
- **The `kind` and its parameters are inside the id.** Alter a swap's
  `amount_in` in flight and the signature breaks. The typed operations of
  Lectures 9–10 get their integrity for free right here.
- **Signatures can't be inside the id** — they sign the id; including them
  would be circular. The comment calls it "commit-then-prove:
  chicken-and-egg." (Bitcoin historically *did* let signature encoding
  wobble the txid — the "transaction malleability" bug that complicated
  everything until SegWit. This design sidesteps it.)

## 4. Authorization: who may spend

```rust
pub fn get_authorised_sender(tx: &Transaction, utxos: &[UnspentTxOut])
    -> Result<String, TxError>
```

For every input: the referenced coin must **exist in the UTXO set** (spent
or fabricated coins simply aren't there — this check alone kills double
spends), all inputs must belong to **one address** (so a transaction has a
single well-defined sender — the typed operations rely on this), and the
signature on each input must verify against that owner's address **over
this transaction's id**. Recall from Lecture 3 that an address *is* a
public key, so the coin itself names the key that must sign. Any failure →
`Err(TxError::Unauthorised)`, deliberately unspecific.

## 5. Conservation: per-asset bookkeeping

The economy has two assets:

```rust
pub enum Asset { Coin, Token }
```

Every output is denominated in exactly one. `validate_transfer` enforces,
**per asset**:

```rust
for asset_id in Asset::ALL {
    let total_in = sum_inputs(tx, utxos, asset_id);
    let total_out = sum_outputs(tx, asset_id);
    if total_out > total_in {
        return Err(TxError::CreatesAsset(asset_id, total_in, total_out));
    }
    // Non-COIN assets must balance exactly — you cannot "tip" the minter in TOKEN.
    if asset_id != Asset::Coin && total_out != total_in {
        return Err(TxError::BurnsAsset(asset_id, total_in, total_out));
    }
}
```

No transfer may output more of an asset than it inputs (no printing money).
COIN may output *less* — the gap is the fee. TOKEN must balance **exactly**
— fees are COIN-only, so a TOKEN gap could only be an accident, and the
protocol refuses to burn value by accident. Note the sums run in `u128`:
a hostile transaction stuffed with near-max `u64` outputs must not be able
to overflow the accumulator and sneak past the comparison.

## 6. The coinbase: the one legal exception

Lecture 6's new money enters through the **coinbase transaction** — always
first in a block:

```rust
pub fn get_coinbase_transaction(minter_address: &str, block_index: u64, total_fees: u64) -> Transaction
```

It has one *fake* input (empty `tx_out_id`, no signature — nothing is
consumed; the fake input's index is set to the block height so every
block's coinbase hashes to a unique id) and exactly one output paying the
minter `get_block_reward(block_index) + total_fees` in COIN.

Being the exception makes it dangerous, so `validate_coinbase_transaction`
is rigid: exactly one input, index equal to the block height, exactly one
output, COIN only, amount **exactly** reward + fees — a minter overpaying
themselves by 1 unit invalidates the whole block. And
`check_duplicate_tx_ins` sweeps every block to reject two transactions
spending the same coin (the within-block double-spend).

## 7. `TxKind`: transactions that *do* things

A plain transfer moves coins. But this ledger also hosts two markets, and
those need operations with *semantics* — trade against the pool, place an
order. Hence:

```rust
pub enum TxKind {
    Transfer,
    Issue,
    Swap        { asset_in: Asset, amount_in: u64, min_amount_out: u64 },
    AddLiquidity { amount_coin: u64, amount_token: u64 },
    RemoveLiquidity { shares: u64 },
    PlaceOrder  { side: Side, price_milli: u64, amount: u64 },
    CancelOrder { order_id: String },
}
```

This is the enum-as-proof-assistant pattern from Lecture 2 at full power.
Each variant carries **exactly its own parameters** — a swap without an
amount is uncompilable, not merely invalid. Every place that must handle
all kinds does so by `match`, so adding a kind forces updating every
validator. And since the kind serializes into the id (§3), parameters are
signature-protected. This is the same conceptual step that separates "a
payment" from "a contract call" on real chains — here done with seven
hand-written variants instead of a virtual machine.

`Issue` deserves a note: it mints new TOKEN — the only asset-creating
operation besides the coinbase — bounded by a hard cap
(`TOKEN_MAX_SUPPLY = 1_000_000`) that every node checks against the *total
existing supply* (Lecture 8 shows that check, which even counts tokens
locked in the pool and order book). A money printer, but a bounded,
auditable one.

## 8. Typed errors: the `TxError` enum

```rust
pub enum TxError {
    IdMismatch, Empty, Unauthorised, BadAddress(String), BadAmount,
    CreatesAsset(Asset, u128, u128), BurnsAsset(Asset, u128, u128),
    BadCoinbase(String), DuplicateTxIn(String),
    BadIssue(String), ExceedsTokenCap(u64),
    BadSwap(String), Slippage { actual: u64, minimum: u64 }, NoLiquidity,
    BadLiquidity(String), BadOrder(String), UnknownOrder(String),
    NotOrderOwner(String), EmptyBlock,
}
```

Every way a transaction can be invalid, as a typed value with a
human-readable message (via `thiserror`). When the HTTP API rejects your
swap, it can tell you `"swap output 43 is below the declared minimum 45
(slippage)"` instead of a bare `false`. For a *teaching* chain, the error
enum is half the curriculum — reading it end to end tells you every rule
the system enforces.

## 9. Where we stand

We know what coins are, what transactions are, how they're authorized, and
what operations exist. What we haven't seen is the machine that takes a
block of transactions and *turns the crank* — validating each against
evolving state and producing the next state. That single function is the
heart of the entire system.

→ [Lecture 8: The ledger state machine](08-the-ledger.md)
