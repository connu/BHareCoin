# Lecture 4 — Blocks and the chain (`block.rs`, parts of `blockchain.rs`)

We have fingerprints (hashes) and consent (signatures). Now we build the
data structure that carries history: the block, and the chain of blocks.
Open `src/block.rs` — it is barely 50 lines — and keep `src/blockchain.rs`
nearby.

## 1. The shape of a block

```rust
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Block {
    pub index: u64,
    pub hash: String,
    pub previous_hash: String,
    /// Unix seconds. Signed, because timestamp arithmetic (clock-drift
    /// windows) subtracts.
    pub timestamp: i64,
    pub data: Vec<Transaction>,
    // Proof-of-Stake fields: who minted this block and under what conditions.
    pub difficulty: u64,
    pub minter_balance: u64,
    pub minter_address: String,
}
```

Walk the fields with me:

- **`index`** — the block's height: genesis is 0, its child is 1, and so
  on. A simple counter, but it appears in validation ("a new block's index
  must be exactly parent + 1") and in monetary policy (halvings happen at
  fixed heights).
- **`hash`** — this block's own fingerprint. Note something odd: the block
  *carries its own hash* as a field. That's a convenience for humans and
  APIs — it is never *trusted*. Validation always recomputes the hash from
  the contents and compares (`BlockError::BadHash` if they differ). Carrying
  your own fingerprint proves nothing; matching it does.
- **`previous_hash`** — the parent block's hash. This one field *is* the
  blockchain, as we discussed in Lecture 1: it interlocks each block with
  all of history before it.
- **`timestamp`** — Unix time (seconds since Jan 1 1970). It is `i64`
  (signed) purely for arithmetic honesty: validation computes things like
  `new.timestamp <= previous.timestamp - 60`, and unsigned subtraction that
  might go negative is a bug waiting to happen. In Proof of Stake the
  timestamp is far more important than it looks — it is the staker's
  lottery ticket number (Lecture 5).
- **`data`** — the payload: a list of transactions. The first is always
  the special "coinbase" transaction paying the minter (Lecture 7).
- **`difficulty`, `minter_balance`, `minter_address`** — the Proof-of-Stake
  paperwork: who claims to have won the lottery for this block, what stake
  they claim to have held, and how hard the lottery was at the time. All
  three are re-checked by every node, never believed.

### A Rust note: the missing validation pass

The file's header comment makes a point worth savoring:

> Structure validation comes for free in Rust: a peer's JSON either
> deserializes into `Block` (typed all the way down into each transaction's
> kind and parameters) or it is rejected by serde.

In dynamically-typed implementations there's usually a function like
`isValidBlockStructure(block)` checking that `index` is a number, `data` is
an array, etc. Here, that check *is* deserialization. If a peer's JSON has
a string where a number belongs, or a transaction whose `kind` is
misshapen, `serde_json::from_str::<Block>` returns `Err` and the message is
dropped. The type system stands guard at the border.

## 2. Hashing a block

```rust
pub fn calculate_hash(
    index: u64,
    previous_hash: &str,
    timestamp: i64,
    data: &[Transaction],
    difficulty: u64,
    minter_balance: u64,
    minter_address: &str,
) -> String {
    let data_json = serde_json::to_string(data).expect("transactions always serialize");
    sha256_hex(&format!(
        "{index}{previous_hash}{timestamp}{data_json}{difficulty}{minter_balance}{minter_address}"
    ))
}
```

Concatenate every field — *except* `hash` itself, obviously — and SHA-256
the result. Every field is inside the fingerprint, so tampering with any of
them (a transaction, the timestamp, the claimed minter) changes the hash
and breaks the child's `previous_hash` link.

Notice `previous_hash` is one of the hashed fields. That is the recursion
that gives the chain its strength: block *n*'s hash commits to block
*n−1*'s hash, which commits to *n−2*'s... A block's hash is effectively a
fingerprint of **all history up to and including itself**.

## 3. The genesis block: the anchor of trust

From `blockchain.rs`:

```rust
pub const GENESIS_TIMESTAMP: i64 = 1465154705;

/// The hard-coded anchor of trust. Every node must have this exact block, so
/// its fields (including the placeholder minter address) are constants.
pub fn genesis_block() -> Block {
    let hash = calculate_hash(0, "", GENESIS_TIMESTAMP, &[], 1, 0, "genesis");
    Block {
        index: 0,
        hash,
        previous_hash: String::new(),
        timestamp: GENESIS_TIMESTAMP,
        data: vec![],
        difficulty: 1,
        minter_balance: 0,
        minter_address: "genesis".into(),
    }
}
```

Every chain needs a first block, and the first block cannot be validated
against a parent — it has none. So it is **hard-coded into the software**.
This is the one and only thing a node accepts without proof, and it's safe
precisely because it's in the source code: to disagree about genesis you'd
have to be running a different program, i.e. a different blockchain
altogether. When a node receives a chain from a peer, the very first check
is `*first != genesis_block() → reject` — using the derived `PartialEq`
from Lecture 2 to compare field by field.

(Genesis mints no coins here: `data` is empty, and Lecture 6's reward
formula returns 0 for height 0. The money supply starts at exactly zero.)

## 4. Validating a new block

Here is the gatekeeper, `is_valid_new_block` in `blockchain.rs`, condensed:

```rust
pub fn is_valid_new_block(new_block: &Block, previous_block: &Block, state: &LedgerState)
    -> Result<(), BlockError>
{
    // 1. Height: must extend the tip by exactly one.
    if new_block.index != previous_block.index + 1 { return Err(BadIndex { .. }); }

    // 2. Linkage: must point at the real parent.
    if new_block.previous_hash != previous_block.hash { return Err(BadPreviousHash); }

    // 3. Timestamp: at most 60s in the future, no more than 60s before the parent.
    if new_block.timestamp <= previous_block.timestamp - 60
        || new_block.timestamp >= get_current_timestamp() + 60 { return Err(BadTimestamp); }

    // 4. Integrity: contents must hash to the claimed hash.
    if calculate_hash_for_block(new_block) != new_block.hash { return Err(BadHash); }

    // 5. Honesty about stake: claimed balance must match the ledger.
    if /* minter_balance ≠ that address's actual COIN balance */ { return Err(BadMinterBalance); }

    // 6. The lottery: this block must actually be a winning ticket.
    if !is_block_staking_valid(...) { return Err(StakeNotWinning); }

    Ok(())
}
```

Checks 1, 2, 4 are the structural chain rules you can now fully explain.
Check 3 exists because timestamps feed the staking lottery — if they were
unconstrained, a minter could claim any timestamp and grind through
lottery tickets at will; bounding them to a ±60-second window around
reality caps that freedom. Checks 5 and 6 are Proof of Stake, next lecture.

Note the return type: `Result<(), BlockError>`, with `BlockError` a proper
enum (`BadIndex`, `BadPreviousHash`, `BadTimestamp`...). When a block is
rejected, the node can say *why* — typed rejection reasons are one of this
rebuild's themes.

And this validates the block's *envelope* only. The transactions inside get
their own, much deeper validation (Lectures 7–8); `add_block` runs both:

```rust
pub fn add_block(&mut self, new_block: Block, mempool: &mut Mempool) -> Result<(), BlockError> {
    is_valid_new_block(&new_block, self.latest_block(), &self.state)?;   // envelope
    let updated_state = process_transactions(&new_block.data, &self.state, new_block.index)?; // contents
    self.chain.push(new_block);
    self.state = updated_state;
    mempool.update(&self.state);
    self.dirty = true;
    Ok(())
}
```

Read the shape of it: *nothing is mutated until everything has passed.* The
new state is computed into a separate value; only after both validations
succeed do we push the block and adopt the state. If anything fails, `?`
returns early and `self` is untouched. Rust's ownership rules make the
discipline structural rather than aspirational.

## 5. The chain as a value

```rust
pub struct Blockchain {
    chain: Vec<Block>,
    state: LedgerState,
    dirty: bool,
}
```

A `Vec<Block>` — genesis at index 0, tip at the end — plus a `state` field
we'll spend Lectures 7–8 on. Conceptually the state is *redundant*: it can
always be rebuilt by replaying every block from genesis (and is, whenever a
chain is received or loaded — `validate_chain_and_build_state` walks the
chain with `.windows(2)`, validating each parent/child pair and folding the
transactions into a fresh state). We keep a live copy only so we don't
replay history on every query.

The `dirty` flag is a tiny host-integration detail: it's set whenever the
chain changes, and the host (main loop / p2p handler) checks
`take_dirty()` to know when to save the chain to disk. Consensus code
stays free of file-system concerns.

## 6. What we can and cannot do so far

With hashes, signatures, blocks, and validation rules, we can already
maintain a tamper-evident, append-only history — *if* someone hands us
blocks. Two enormous questions remain:

1. **Who gets to produce the next block?** (Lecture 5: Proof of Stake)
2. **What do the transactions inside actually mean?** (Lectures 6–8)

→ [Lecture 5: Proof of Stake](05-proof-of-stake.md)
