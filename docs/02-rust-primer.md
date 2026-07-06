# Lecture 2 — Just enough Rust

You cannot read this codebase without reading Rust, so this lecture teaches
exactly the Rust that appears in it — no more. It is a *reading* course, not
a writing course. By the end, no line in `src/` should look like magic.

Rust's reputation is "the language that makes you handle every error and
every edge case at compile time." That is precisely why it was chosen here:
a blockchain is consensus-critical software where a single unhandled edge
case means nodes disagreeing about money. You will see, over and over, the
compiler being used as a proof assistant.

## 1. Variables, types, functions

```rust
let x = 5;              // immutable by default — cannot be reassigned
let mut y = 5;          // 'mut' opts in to mutability
y += 1;

fn add(a: u64, b: u64) -> u64 {
    a + b               // no 'return' needed: the last expression IS the value
}
```

Two things to absorb. First, **immutability is the default**; when you see
`mut`, the author is *announcing* that something changes. Second, a block's
last expression (no semicolon) is its value — you'll see function bodies
that are just one expression.

### The number types (these matter enormously here)

| Type | What it is |
|------|------------|
| `u64` | unsigned (never negative) 64-bit integer, 0 to ~18.4 quintillion |
| `u128` | unsigned 128-bit integer — used for intermediate math that might overflow 64 bits |
| `i64` | signed 64-bit integer — used for timestamps (subtraction can go negative) |
| `f64` | 64-bit floating point — **banned from consensus code** in this project |
| `usize` | the machine's native index type; what `.len()` returns |

Why ban floats from consensus? Floating-point math can round differently
across platforms and is famously non-associative (`(a+b)+c ≠ a+(b+c)`). Two
nodes computing a trade slightly differently would disagree about the ledger
— a chain split. So every amount in this codebase is an integer, every
intermediate product is done in `u128` so it can't overflow, and division
always rounds in a *specified* direction. Floats appear only in analytics
and the simulator, which never feed back into consensus.

Casting between types is explicit: `x as f64`, `u128::from(x)`,
`u64::try_from(big)` (which can fail — see `Result` below).

## 2. Structs: bundles of named fields

```rust
pub struct Block {
    pub index: u64,
    pub hash: String,
    pub previous_hash: String,
    // ...
}

let b = Block { index: 0, hash: h, previous_hash: String::new(), /* ... */ };
println!("{}", b.index);        // field access with a dot
```

`pub` means "visible outside this module." `String::new()` is an empty
string. Methods are attached in an `impl` block:

```rust
impl Blockchain {
    pub fn latest_block(&self) -> &Block {
        self.chain.last().expect("the chain is never empty")
    }
}
```

`&self` means "this method reads the struct"; `&mut self` means "this method
may modify it." Calling looks like `chain.latest_block()`.

## 3. Enums and `match`: the load-bearing feature

A Rust `enum` is a type that is *exactly one of* several variants — and each
variant can carry its own data. This is the single most important feature
for this codebase:

```rust
pub enum TxKind {
    Transfer,
    Swap { asset_in: Asset, amount_in: u64, min_amount_out: u64 },
    PlaceOrder { side: Side, price_milli: u64, amount: u64 },
    CancelOrder { order_id: String },
    // ...
}
```

A `TxKind` value is a `Transfer`, **or** a `Swap` (which necessarily carries
an `asset_in`, an `amount_in`, and a `min_amount_out`), **or** ... A "swap
with a missing amount" is not an invalid value you must check for — it is a
type error that won't compile. The docs call this *making invalid states
unrepresentable*.

You consume an enum with `match`, and the compiler **forces you to handle
every variant**:

```rust
match &tx.kind {
    TxKind::Transfer => validate_transfer(tx, utxos),
    TxKind::Swap { .. } => validate_swap(tx, utxos, pool),
    TxKind::PlaceOrder { .. } => validate_place_order(tx, utxos),
    // forget a variant → compile error. You CANNOT forget to validate a kind.
}
```

`{ .. }` means "and ignore the fields." To extract fields:

```rust
let TxKind::Swap { asset_in, amount_in, min_amount_out } = tx.kind else {
    return Err(TxError::BadSwap("not a swap transaction".into()));
};
// from here down, asset_in / amount_in / min_amount_out are plain variables
```

That `let ... else` pattern — "destructure it, or bail out" — appears in
nearly every validator in this project. Learn to read it and half the
codebase opens up.

## 4. `Option` and `Result`: no nulls, no exceptions

Rust has no `null` and no exceptions. Instead, two everyday enums:

```rust
enum Option<T> { Some(T), None }        // a value that might be absent
enum Result<T, E> { Ok(T), Err(E) }     // an operation that might fail, with a REASON
```

A function that might not find something returns `Option`; one that can fail
returns `Result`. The type signature *is* the documentation:

```rust
pub fn validate_transfer(tx: &Transaction, utxos: &[UnspentTxOut]) -> Result<(), TxError>
```

"Give me a transaction; I'll return `Ok(())` (unit — 'nothing, but fine') or
`Err(TxError::...)` telling you exactly what was wrong." Compare the
TypeScript original, which logged a string and returned `false`. Here the
rejection reason is a typed value — the HTTP API can show it to the user.

Ways you'll see these handled:

```rust
let out = maybe_out?;              // '?' = if Err/None, return it up right now
let out = maybe_out.unwrap_or(0);  // default if absent
let out = maybe_out.expect("swap was validated");  // crash with message if absent —
                                   // used ONLY where absence is a bug, not an input
if let Some(order) = book.find(id) { /* use order */ }
let Ok(blocks) = serde_json::from_str(&raw) else { return None; };
```

A subtle idiom you'll meet in `crypto.rs`: hostile input failing to parse is
**invalid, not exceptional** — verification returns `false` rather than
crashing, because "a peer sent garbage" is a normal Tuesday.

## 5. Ownership and borrowing (just enough to read)

Rust's famous feature. Every value has exactly one owner; when the owner
goes out of scope the value is freed. You don't need the full theory to
*read* this code — you need three signatures:

```rust
fn takes_a_look(x: &Thing)        // borrows it read-only ('a reference')
fn modifies(x: &mut Thing)        // borrows it writable — exclusively
fn consumes(x: Thing)             // takes ownership; caller loses it
```

And one method: `.clone()` makes an independent deep copy. Consensus code
here often clones state on purpose — `ledger::process_transactions` clones
the current state, mutates the *copy*, and only on success does the caller
adopt it. Failure physically cannot half-update the real state. That is
ownership used as a safety mechanism.

`&[T]` is a "slice": a read-only view of a list. `Vec<T>` is a growable
owned list. `String` is an owned string; `&str` a borrowed view of one.

## 6. Iterators: the chains of `.filter().map().sum()`

Rust loves processing collections as pipelines:

```rust
let balance: u64 = utxos.iter()
    .filter(|u| u.address == address && u.asset_id == asset_id)
    .map(|u| u.amount)
    .sum();
```

Read it like English: iterate the unspent outputs, keep the ones owned by
this address in this asset, extract each amount, add them up. The `|u| ...`
syntax is a **closure** — an inline anonymous function. Other combinators
you'll meet: `.find(...)` (first match, as an `Option`), `.any(...)`,
`.position(...)`, `.collect()` (gather into a `Vec` or map),
`.enumerate()` (pair each item with its index), `.windows(2)` (overlapping
pairs — used to validate each block against its predecessor).

## 7. Traits and `#[derive(...)]`

A **trait** is an interface: a set of methods a type promises to provide.
You'll mostly meet traits through `derive`, which auto-implements them:

```rust
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Block { /* ... */ }
```

- `Clone` — enables `.clone()`.
- `Debug` — enables `{:?}` debug-printing.
- `PartialEq` — enables `==` (used to compare a received genesis block
  against the hard-coded one!).
- `Serialize` / `Deserialize` — from the **serde** library: convert to/from
  JSON. This one is quietly profound here: when a peer sends a block as
  JSON, *deserializing it into the typed `Block` struct is itself the
  structure check*. A block with a malformed transaction kind simply fails
  to parse. There is no separate "is this shaped right?" pass.

Attributes like `#[serde(rename_all = "camelCase")]` tune the JSON field
names (Rust uses `snake_case`, the API uses `camelCase`).

## 8. Modules, crates, tests

Each file in `src/` is a **module**; `lib.rs` lists them (`pub mod amm;` …).
`use crate::transaction::Transaction;` imports across modules. The project
is both a **library** (all the logic) and a **binary** (`main.rs` wires the
library into a runnable node) — so the tests in `tests/` exercise exactly
the code the node runs.

Tests are functions marked `#[test]`, asserting with `assert!` /
`assert_eq!`; `cargo test` runs them all. Comments starting `//!` at the top
of a file are the module's documentation — **read these first, always**;
in this codebase they carry much of the teaching.

## 9. Shared state and concurrency (for Lectures 12–13)

The node runs several tasks at once (HTTP server, peer connections, a
once-per-second minting loop) using **tokio**, an async runtime. `async fn`
declares a function that can pause at `.await` points without blocking the
whole program; `tokio::spawn(...)` launches a task.

They all share one `Node` value through:

```rust
pub type SharedNode = Arc<Mutex<Node>>;
```

- `Mutex<T>` — a lock. Only one task may hold it at a time; `.lock()` gets
  exclusive access. This makes each state change atomic.
- `Arc<T>` — "atomically reference-counted" shared ownership: many tasks
  hold handles to the *same* value; it's freed when the last handle drops.

House rule (stated in `node.rs`): take the lock, do quick synchronous work,
release — never hold the lock across an `.await`. Network sends go through
**channels** (`mpsc::unbounded_channel()` — a queue between tasks) so no
lock is ever held while waiting on the network.

## 10. Odds and ends you'll bump into

```rust
"{previous_hash}{minter_address}{timestamp}"   // format string: variables inline in braces
format!(...)   // builds a String; println! prints one
BTreeMap<K, V> // a map that iterates in sorted key order — deterministic,
               // which is why consensus state uses it (HashMap order is random!)
HashSet<T>     // fast "have I seen this before?" set — used for double-spend checks
x.checked_sub(y)     // subtraction that returns None on underflow instead of panicking
x.saturating_sub(y)  // subtraction that floors at 0
big.div_ceil(n)      // division rounding UP (the order book's escrow uses this)
x.isqrt()            // integer square root (AMM initial shares)
thiserror            // a library that turns an enum into a proper error type
                     // with a message per variant — see TxError in transaction.rs
```

---

That's the whole toolkit. From here on, every lecture reads real code.
→ [Lecture 3: Hashes and signatures](03-hashing-and-signatures.md)
