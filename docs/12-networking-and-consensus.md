# Lecture 12 — Networking and consensus (`p2p.rs`, `storage.rs`)

One node with a ledger is a database. The blockchain properties — no single
point of failure, no trusted party — only exist once *many* nodes hold the
same ledger and keep each other honest. This lecture is about how nodes
talk, how a newcomer catches up, and how disagreements get resolved.

## 1. Gossip, not broadcast

There is no central server to announce blocks. Instead, nodes **gossip**:
each node keeps direct connections to a few peers; when it learns something
new, it tells them; they tell *their* peers; information spreads like
rumor — reliably reaching everyone in a few hops, with no coordinator.

Connections here are **WebSockets** (persistent two-way TCP pipes,
`tokio-tungstenite`), and — a laboratory safety choice worth noticing —
the node listens on `127.0.0.1` only and *never dials a peer on its own*:
peers exist only when you add them explicitly (the `PEERS` env var or
`POST /peers`). Real chains have peer discovery; this one stays firmly on
your machine.

## 2. A five-sentence language

The entire inter-node protocol is one enum:

```rust
pub enum P2pMessage {
    QueryLatest,                        // "what's your newest block?"
    QueryAll,                           // "send me your whole chain"
    ResponseBlockchain(Vec<Block>),     // "here are blocks" (one, or all)
    QueryPool,                          // "what's in your mempool?"
    ResponsePool(Vec<Transaction>),     // "here are pending transactions"
}
```

Serialized as JSON with a `type` tag. And remember Lecture 4: *parsing is
validating* — an inbound message either deserializes into this enum (typed
all the way down into every transaction's parameters) or is ignored with a
log line. On connect, a node immediately sends `QueryLatest` +
`QueryPool`: "where's your chain, and what's pending?" — sync starts
itself.

Two push helpers drive propagation: `broadcast_latest` (our new tip, sent
whenever we mint or accept a block) and `broadcast_pool` (sent when our
mempool gains transactions).

## 3. The sync algorithm

The heart is `handle_blockchain_response` — what to do when a peer hands us
blocks. Four cases, in order:

```
received tip.index <= our tip.index      → do nothing (we're not behind)
received tip extends our tip directly    → add_block (full validation!)
received only a tip, but it's far ahead  → send QueryAll (we need their history)
received a whole chain                   → replace_chain (fork choice decides)
```

Study the *shape*: the common case (one new block extending our tip) costs
one block's validation. Only when we're genuinely behind do we pull the
full chain. And when we accept anything, we re-broadcast our new tip — that
re-gossip is what carries a block across nodes that aren't directly
connected. `ResponsePool` mirrors this for transactions: add what's new
(each fully validated by the mempool — Lecture 8 §5), and if anything was
new, relay.

Notice also what sync *is*: `replace_chain` → `validate_chain_and_build_
state` → replay every block from genesis through the Lecture 8 transition.
A joining node doesn't download "the state"; it downloads *history* and
recomputes the state itself. Verify, don't trust, applied to the entire
past.

## 4. Fork choice: the heaviest chain wins

Now the deep question. Two valid chains exist — ours, and a peer's that
disagrees about recent blocks (Lecture 1's fork: two lottery winners in
the same second, or a network partition healing). Which is *the*
blockchain? The rule:

```rust
pub fn replace_chain(&mut self, new_chain: Vec<Block>, mempool: &mut Mempool)
    -> Result<(), BlockError>
{
    let rebuilt_state = validate_chain_and_build_state(&new_chain)?;  // valid?
    if cumulative_difficulty(&new_chain) <= cumulative_difficulty(&self.chain) {
        return Err(BlockError::NotHeavier);                           // heavier?
    }
    self.chain = new_chain;
    self.state = rebuilt_state;
    mempool.update(&self.state);   // re-check every pending tx against the new world
    ...
}
```

where `cumulative_difficulty` is simply the sum of every block's
difficulty. **Not the longest chain — the heaviest.** Why does length
fail? Difficulty adjusts (Lecture 5): blocks minted while difficulty was 4
are four times rarer — four times harder to have produced — than blocks at
difficulty 1. An attacker could mint a *long* private chain of easy blocks;
they cannot cheaply mint a *heavy* one. Summed difficulty measures the
stake-weighted rarity a chain embodies, so preferring the heaviest chain
means preferring the history that the most staking power stands behind.

Both conditions matter, in order: an invalid chain is rejected no matter
how heavy (a peer can't win with fabricated difficulty numbers — every
block's lottery is re-verified during replay); a valid-but-not-heavier
chain is politely declined (`NotHeavier` — ties keep the incumbent, so the
network doesn't flap between equal forks).

Because every node applies the same deterministic rule to the same data,
forks self-heal: the moment one branch gains a block, it's heavier;
everyone converges on it; the losing branch's transactions fall back into
mempools (any that conflict with the winning history simply fail
revalidation and evaporate). No meeting was held. **Consensus is an
emergent property of shared rules**, and you have now seen every rule.

You can watch all of this happen with the two-terminal demo in the README:
start a second node with `PEERS=ws://127.0.0.1:6001` and watch it query,
replay, and independently reconstruct the identical UTXO set, pool, and
order book.

## 5. Concurrency: the shape of the networking code

`run_connection` is worth reading as a tokio pattern. Each peer connection
is one spawned task, holding the WebSocket. Other parts of the node never
touch the socket — they push messages into the peer's **channel**
(`mpsc::unbounded_channel`), and the task's `tokio::select!` loop forwards
outbound messages and handles inbound ones, whichever is ready first. When
either direction closes, the loop exits and the peer is removed from the
table.

Why channels instead of just writing to the socket directly? The node's
house rule (Lecture 13): *never hold the node lock across an `.await`*.
Handlers lock the node, compute a reply synchronously, drop the lock, and
the actual network send happens later in the connection task. No lock is
ever held while waiting on a slow peer — one stalled connection cannot
freeze consensus.

## 6. Persistence: the log is the truth (`storage.rs`)

Thirty lines that complete the state-is-a-fold story:

```rust
pub fn save_chain(path: &Path, blocks: &[Block])       // write the block log as JSON
pub fn load_chain(path: &Path) -> Option<Vec<Block>>   // parse it back — or None
```

Only the **block log** is saved. Not the UTXO set, not the pool, not the
book — all derived, all rebuilt by replay on load. And the module header
states the security posture perfectly:

> We NEVER trust the file: on load the chain is handed to the normal
> full-validation path, exactly as if a peer had sent it. A corrupt or
> tampered file simply fails to load and we start from genesis.

`Blockchain::adopt_chain` runs the identical replay-validation as
`replace_chain`, minus the heavier-than comparison (there's no incumbent
at boot). Edit one amount in `data/chain-3001.json` by hand and restart:
the node prints `ignoring saved chain` and begins again from block 0. Your
own disk gets the same skepticism as a stranger — which is the only
consistent position, since a file on disk *is* just an old message from an
untrusted world.

The `dirty` flag from Lecture 4 closes the loop: every chain change marks
the blockchain dirty; the host calls `persist_if_dirty` after each
operation; saving happens exactly when something changed.

→ [Lecture 13: The running node](13-the-node.md)
