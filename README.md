# rustchain — a synthetic economy laboratory in Rust

An educational Proof-of-Stake blockchain that is also a **closed synthetic
macroeconomy**: a multi-asset UTXO ledger with a fee market, algorithmic
monetary policy (halvings toward a hard cap), an agent-based economy of
autonomous actors, **two market structures for the same trading pair** — a
constant-product AMM *and* an on-chain limit order book — and a live analytics
dashboard. All local, all inspectable.

This is the Rust rebuild of [`naivechain-ts`](../blockchain) (TypeScript). It
keeps the same protocol ideas and dashboard, and goes further where Rust lets
it: integer-only consensus arithmetic, an exhaustive typed transaction model,
typed rejection reasons, and the new limit order book.

> **Not production software.** No slashing, no finality, trivial parameters,
> localhost only. It is a laboratory: the point is to watch a whole economy —
> money, markets, inequality — run on rules you can read.

**New to Rust or blockchains?** Start with the [`docs/`](docs/00-welcome.md)
lecture series: 15 lectures that explain the entire codebase from the ground
up, assuming no prior knowledge of either.

## Quick start

```sh
SIM=1 cargo run --release     # full economy demo → http://127.0.0.1:3001
cargo test                    # 31-test suite
cargo clippy --all-targets    # lints (clean)
```

With `SIM=1` the node mints blocks, then automatically: seeds ten actors with
COIN by wealth profile → mints the TOKEN supply → seeds the AMM pool → hands
traders inventory → and lets the agents loose. Within a couple of minutes the
dashboard shows a living economy: a fee market, a moving TOKEN price chasing a
drifting fair value, a two-sided order book with a live spread, and a Gini
coefficient you can watch move.

## Environment variables

| Var | Default | Meaning |
|-----|---------|---------|
| `HTTP_PORT` | `3001` | REST API + dashboard port |
| `P2P_PORT` | `6001` | Websocket gossip port |
| `PEERS` | *(empty)* | Comma-separated `ws://host:port` peers to dial at boot |
| `MINT` | `0` | `1` = start the Proof-of-Stake minting loop immediately |
| `SIM` | `0` | `1` = full economy demo (minting + auto-seed + simulator) |
| `PERSIST` | `1` | `0` = don't save/load the chain to disk |
| `WALLET_FILE` | `wallets/wallet-<port>.key` | This node's private key |
| `SIM_DIR` | `wallets/sim-<port>` | Simulator actors' keys |
| `CHAIN_FILE` | `data/chain-<port>.json` | Persisted block log |

Two-node demo:

```sh
SIM=1 cargo run --release                                        # terminal 1
HTTP_PORT=3002 P2P_PORT=6002 PEERS=ws://127.0.0.1:6001 \
  cargo run --release                                            # terminal 2
```

The second node syncs the chain, replays every block, and independently
reconstructs the identical UTXO set, AMM pool, and order book.

## The two markets

Both markets trade TOKEN against COIN, both live entirely in consensus, and
arbitrage keeps them aligned:

- **AMM** (`amm.rs`) — a constant-product pool (Uniswap mechanism). Always
  quotes a price; big trades pay slippage; LPs earn the 0.3% fee.
- **Limit order book** (`orderbook.rs`) — name your own price. Placing an
  order escrows its funds into the book (buys lock `ceil(amount·price)` COIN,
  sells lock the TOKEN). Matching is deterministic **price-time priority** and
  executes at the *resting* order's price, so takers get price improvement and
  makers get exactly what they quoted. Fills, refunds, and cancels pay out as
  protocol-derived UTXOs. Prices are integer milli-COIN per TOKEN — no floats
  anywhere in consensus.

The conservation identity extends across both: **total COIN = wallet UTXOs +
AMM reserve + order-book escrow = cumulative block subsidy**, always.

## Architecture (`src/`)

| Module | Role |
|--------|------|
| `crypto.rs` | SHA-256, secp256k1 keys, ECDSA sign/verify (k256) |
| `block.rs` | Block shape + hashing (serde is the structure check) |
| `pos.rs` | Proof-of-Stake staking lottery (512-bit integer math) |
| `monetary.rs` | Block subsidy, halving schedule, hard cap |
| `transaction.rs` | Multi-asset UTXO; `TxKind` enum carries each kind's params; typed `TxError` |
| `amm.rs` | Constant-product AMM: pool math, swap/liquidity validation |
| `orderbook.rs` | Limit order book: escrow, matching engine, cancels |
| `ledger.rs` | `LedgerState` (UTXOs + pool + LP shares + book) + the pure state transition |
| `mempool.rs` | Pending transactions, revalidated on every chain change |
| `wallet.rs` | Keys, balances, builders/signers for every tx kind |
| `blockchain.rs` | Chain, validation, difficulty, fork choice, minting |
| `economics.rs` | Analytics: supply, Gini, Lorenz, velocity, market history |
| `simulator.rs` | Agent economy: arbitrageurs, market makers, spenders |
| `storage.rs` | Persist the block log (re-validated on load) |
| `p2p.rs` | Websocket gossip (5 message types) with explicit peers |
| `http.rs` | axum REST API + serves the dashboard |
| `node.rs` / `main.rs` | Shared node state and wiring |

## REST API

Everything the dashboard uses is plain JSON over localhost:

- Chain: `GET /blocks`, `GET /block/{hash}`, `GET /utxos`, `GET /pool`
- Economy: `GET /economics`, `/history`, `/richlist`, `/lorenz`
- AMM: `GET /market`, `GET /market/history`, `POST /swap {assetIn, amountIn}`,
  `POST /liquidity {action, amountToken|shares, initialCoin?}`,
  `POST /token/issue {amount}`
- **Order book**: `GET /orderbook`,
  `POST /orders {side:"buy"|"sell", price, amount}` (price in COIN/TOKEN, or
  send `priceMilli` for exact integers), `POST /orders/cancel {orderId}`
- Wallet: `GET /address`, `GET /balance`, `GET /balance/{address}`,
  `POST /transactions {address, amount, fee?}`
- God mode: `POST /faucet {address, amount}`, `GET|POST /sim*`, `GET|POST /minter*`
- Peers: `GET /peers`, `POST /peers {peer:"ws://…"}`

## Safety

Localhost-only (`127.0.0.1` for HTTP and p2p), no peer discovery (peers only
when explicitly added), the dashboard is fully self-contained (inline SVG, no
CDN), and all keys/chain data stay under the project dir (`wallets/`, `data/`,
gitignored).
