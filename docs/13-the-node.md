# Lecture 13 — The running node (`node.rs`, `main.rs`, `http.rs`)

Every previous lecture built a component. This one assembles the machine:
one operating-system process that is simultaneously a validator, a minter,
a wallet, a web server, a peer, and (optionally) a puppet-master for ten
robot traders. The assembly is small — `node.rs` is forty lines, `main.rs`
about 150 — because the components were designed to compose.

## 1. `Node`: everything one participant owns

```rust
pub struct Node {
    pub blockchain: Blockchain,          // the chain + ledger state (L4, L8)
    pub mempool: Mempool,                // pending transactions (L8)
    pub wallet: Wallet,                  // this node's keypair (L11)
    pub simulator: EconomySimulator,     // the robot actors (L14)
    pub minting: bool,                   // is the lottery loop active?
    pub chain_file: Option<PathBuf>,     // where to persist; None = don't
}

pub type SharedNode = Arc<Mutex<Node>>;
```

That type alias is the whole concurrency architecture. Recall Lecture 2 §9:
`Arc` lets many tasks hold the same value; `Mutex` makes each access
exclusive. Every task — the HTTP server, each peer connection, the
once-per-second loop — holds a `SharedNode` and takes the lock for each
piece of work. One lock is a deliberately boring design: no deadlocks
possible (there's nothing else to lock), no data races (the compiler
enforces the mutex — you *cannot* touch `Node` without locking; try it and
Rust won't compile), at the price of no parallelism inside the node. For a
laboratory chain, boring is correct.

The discipline that makes one big lock safe is stated in the module header:
**lock → do quick synchronous work → release; never hold the lock across an
`.await`.** Network I/O goes through channels (Lecture 12 §5), so no
handler ever waits on the network while holding consensus hostage.

## 2. `main.rs`: boot sequence

Read `main()` top to bottom; it is the whole story of a node's life:

1. **Configuration** — plain environment variables (`HTTP_PORT`,
   `P2P_PORT`, `PEERS`, `MINT`, `SIM`, `PERSIST`, file paths — the README
   has the table), each with a sensible default. No config files, no CLI
   parser; the smallest thing that works.
2. **Identity** — `Wallet::open(...)`: load or create this node's key.
   Same for the simulator's ten actor wallets.
3. **Resurrection** — if persistence is on, `load_chain` + `adopt_chain`:
   replay-validate our own saved history (Lecture 12 §6), or start from
   genesis if there isn't one / it fails.
4. **Sharing** — wrap everything into the `Arc<Mutex<Node>>`.
5. **Networking** — spawn the p2p listener; dial any configured peers.
6. **The heartbeat** — spawn the once-per-second loop (below).
7. **The front door** — start the HTTP server. This call never returns;
   the node runs until you kill it.

### The heartbeat loop

```rust
let mut ticker = tokio::time::interval(Duration::from_secs(1));
loop {
    ticker.tick().await;
    // lock the node, then:
    //   1. if minting: one Proof-of-Stake lottery attempt   (Lecture 5)
    //   2. if SIM mode and not yet seeded: fund the actors once the
    //      treasury is rich enough
    //   3. simulator.tick(): the actors act                 (Lecture 14)
    //   4. persist_if_dirty()
    // release the lock, THEN broadcast (block and/or pool) to peers
}
```

Once per second — matching the lottery's one-ticket-per-second cadence
(Lecture 5: the timestamp is the only free variable, and it moves once a
second). Note the shape: all state work happens inside one short lock
scope; the broadcasts happen *after* release. Note also the compound
effect of tiny pieces: `attempt_to_mint_block` might add a block, which
runs `process_transactions`, updates the mempool, marks the chain dirty —
and then one `broadcast_latest` ripples it across the network. In SIM
mode, this loop *is* the economy's clock.

## 3. `http.rs`: the front door

The HTTP server (using **axum**, a Rust web framework) serves two things:
the dashboard (a single self-contained HTML file, `public/index.html`,
embedded into the binary at compile time via `include_str!` — the node is
one file with no assets to deploy) and a JSON REST API. The routes fall
into natural groups, and by now you can name the lecture behind each:

| Group | Routes | Lecture |
|---|---|---|
| Chain | `GET /blocks`, `/block/{hash}`, `/utxos` | 4, 7 |
| Economics | `GET /economics`, `/history`, `/richlist`, `/lorenz` | 14 |
| AMM | `GET /market`, `/market/history`; `POST /swap`, `/liquidity`, `/token/issue` | 9 |
| Order book | `GET /orderbook`; `POST /orders`, `/orders/cancel` | 10 |
| Wallet | `GET /address`, `/balance`, `/balance/{addr}`; `POST /transactions` | 11 |
| Mempool | `GET /pool` | 8 |
| God mode | `POST /faucet`, `/sim/*`, `/minter/*` | 14 |
| Peers | `GET /peers`, `POST /peers` | 12 |

Every write endpoint follows one template, worth internalizing because it
chains three lectures together:

```rust
async fn swap(State(state): State<AppState>, Json(body): Json<SwapBody>) -> ApiResult {
    let built = {
        let node = lock(&state);                       // take the lock...
        node.wallet.create_swap(...)                   // wallet BUILDS (L11)
    };                                                 // ...lock released here
    submit(&state, built, "swap failed (...)")
}
```

and `submit` does: mempool `add_transaction` — the **full validation** of
Lecture 8, even for our own wallet's work — then `broadcast_pool` to gossip
it (Lecture 12), returning either `201 Created` with the transaction JSON
or `400` with the typed `TxError` rendered as a message. Build → validate →
gossip; the block inclusion happens whenever a lottery is won, here or on
any peer.

Small border details you'll notice in the file: the API speaks camelCase
(serde renames), the order endpoint accepts a friendly float `price` and
converts to integer `priceMilli` *at the border* (floats never pass it —
Lecture 10 §2), and `book_view` aggregates raw orders into the price-level
"depth ladder" a trading UI expects, plus your own open orders.

### God mode, honestly labeled

`POST /faucet` hands out treasury COIN; `/sim/*` starts, stops, seeds, and
throttles the simulator; `/minter/*` toggles the lottery loop. Note what
these *don't* do: bypass consensus. The faucet is an ordinary signed
transfer from the node's wallet; sim actors sign real transactions. God
mode here means *owning a rich wallet and a control panel*, not editing
the ledger — the ledger has no edit API, by construction. On a real chain
these endpoints wouldn't exist because nobody would hold the treasury key;
the mechanism they exercise is unchanged.

### Localhost, deliberately

Both servers bind `127.0.0.1`. This API controls a wallet with **no
authentication** — anyone who can reach it can spend the node's coins.
On localhost, "anyone" is you. Binding `0.0.0.0` would hand your (toy)
treasury to your Wi-Fi. Real node software (e.g. Bitcoin Core's RPC)
guards this same surface with auth tokens and cookie files; the lab
version guards it with unreachability.

## 4. The dashboard

`public/index.html` polls those GET endpoints every couple of seconds and
renders: the chain, supply and halving countdown, fee and block-time
charts, the AMM price chasing the simulator's fair value, the order book's
depth ladders and spread, the rich list with actor names, and the Lorenz
curve / Gini gauge. Everything on it is a view over endpoints you can
`curl` yourself — the dashboard holds no state and no privileges. It's
self-contained (inline SVG and JS, no CDN) so the whole lab stays
network-silent except for what *you* run.

One module remains: the one that makes the dashboard worth watching.

→ [Lecture 14: The synthetic economy](14-the-economy.md)
