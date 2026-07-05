# naivechain-ts

An educational Proof-of-Stake blockchain built from scratch in TypeScript, inspired by
[Naivecoin](https://lhartikk.github.io/) / NaivecoinStake. Everything runs locally,
binds to `127.0.0.1` only, never dials a peer you didn't explicitly add, and uses no
dependencies except [`ws`](https://github.com/websockets/ws) (all cryptography is
Node's built-in `node:crypto`).

**This is a learning project. Nothing about it is secure enough for real money.**

## Quick start

```sh
npm install
MINT=1 npm run dev
```

Then open **http://127.0.0.1:3001** — the explorer + wallet UI. You'll see the node
minting blocks (fast at first, settling toward one per ~10 seconds as difficulty
adjusts), earning 50 coins per block.

A wallet keypair is auto-generated on first run at `wallets/wallet-3001.key`
(gitignored). Delete it to get a fresh identity.

## Run a local two-node network

Terminal 1 — a minting node:

```sh
MINT=1 npm run dev
```

Terminal 2 — a second node that peers with the first:

```sh
HTTP_PORT=3002 P2P_PORT=6002 PEERS=ws://127.0.0.1:6001 npm run dev
```

Open http://127.0.0.1:3001 and http://127.0.0.1:3002 side by side. Node 2 syncs the
chain on connect and follows along. Send coins from node 1's UI to node 2's address
(shown at the top of node 2's page) and watch the transaction sit in both pools, then
confirm into a block. Add more nodes the same way; peers gossip blocks and
transactions to each other. You can also connect peers at runtime from the UI or via
`POST /peers`.

### Configuration (environment variables)

| Variable      | Default                    | Meaning                                  |
|---------------|----------------------------|------------------------------------------|
| `HTTP_PORT`   | `3001`                     | REST API + UI port (localhost only)      |
| `P2P_PORT`    | `6001`                     | Websocket p2p port (localhost only)      |
| `PEERS`       | *(none)*                   | Comma-separated `ws://` URLs to dial     |
| `MINT`        | off                        | `1` = start the minting loop on boot     |
| `WALLET_FILE` | `wallets/wallet-<HTTP_PORT>.key` | Private key location               |

## REST API

| Method | Path                | Description                                    |
|--------|---------------------|------------------------------------------------|
| GET    | `/`                 | Explorer + wallet UI                           |
| GET    | `/blocks`           | The full chain                                 |
| GET    | `/block/:hash`      | One block by hash                              |
| GET    | `/utxos`            | Current unspent-output set (the ledger state)  |
| GET    | `/address`          | This node's wallet address                     |
| GET    | `/balance`          | This node's balance                            |
| GET    | `/balance/:address` | Any address's balance                          |
| GET    | `/pool`             | Pending (unconfirmed) transactions             |
| POST   | `/transactions`     | `{"address": "...", "amount": 5}` — send coins |
| GET    | `/minter`           | Minting status                                 |
| POST   | `/minter/start`     | Start the Proof-of-Stake minting loop          |
| POST   | `/minter/stop`      | Stop it                                        |
| GET    | `/peers`            | Connected peers                                |
| POST   | `/peers`            | `{"peer": "ws://127.0.0.1:6002"}` — connect    |

Example:

```sh
curl -s http://127.0.0.1:3001/balance
curl -s -X POST http://127.0.0.1:3001/transactions \
  -H 'content-type: application/json' \
  -d '{"address": "<66-hex-char address>", "amount": 5}'
```

## Architecture

```
src/
  crypto.ts           SHA-256, secp256k1 keys, ECDSA sign/verify (node:crypto only)
  block.ts            Block shape, block hashing, structure validation
  pos.ts              The Proof-of-Stake lottery + timing constants
  transaction.ts      UTXO model: TxIn/TxOut, coinbase, full tx validation
  transactionPool.ts  Pending transactions awaiting inclusion in a block
  wallet.ts           Key storage, balance, building + signing transactions
  blockchain.ts       The chain: validation, fork choice, minting, ledger state
  p2p.ts              Websocket gossip: sync blocks and pool with explicit peers
  http.ts             REST API + serves the UI
  main.ts             Wiring: config, minting loop, startup
public/
  index.html          Self-contained explorer + wallet UI (vanilla JS)
```

### How a coin moves (the whole system in one paragraph)

Your wallet holds a private key; your **address** is the matching public key. The
ledger is not account balances but **UTXOs** — unspent transaction outputs, like
banknotes made out to an address. To pay someone, your wallet picks enough of its
notes, signs the transaction id with your private key (proving ownership without
revealing the key), pays the receiver, and returns change to itself. The transaction
gossips into every node's **pool**. Whoever mints the next block sweeps the pool in,
plus a **coinbase** transaction paying themselves 50 new coins. Every node then
independently re-validates the block, every transaction, and every signature before
accepting it — trust nothing, verify everything.

### How Proof of Stake decides who mints

Once per second, a minting node checks:

```
SHA256(previousHash + minterAddress + timestamp)  ≤  2^256 × (balance + 1) / difficulty
```

The left side is a lottery ticket the minter cannot manipulate — the only free input
is the timestamp, and other nodes reject timestamps outside a ±60s window. The right
side (the target) scales with the minter's **balance**: more stake, proportionally
more winning seconds. `difficulty` re-adjusts every 10 blocks to keep block time near
10 seconds regardless of how much total stake is playing. The `+1` is an educational
bootstrap so a coinless network can produce its first blocks (real PoS chains solve
this with a genesis premine or a PoW phase).

Fork choice: the chain with the highest **cumulative difficulty** wins — not the
longest chain, since length could be faked with cheap low-difficulty blocks.

### Known simplifications (on purpose)

- Block/tx hashing concatenates fields without delimiters (field-boundary ambiguity);
  real chains use canonical binary serialization.
- "Nothing at stake" is unsolved here, as in most simple PoS designs: minting costs
  nothing per attempt, so nothing punishes minting on multiple forks at once. Real
  PoS (e.g. post-merge Ethereum) adds slashing, finality, and validator deposits.
- A rich staker wins proportionally often — there is no randomness beacon, committee
  selection, or stake aging.
- The chain lives in memory only: restarting a node resets it to genesis (it will
  re-sync from peers if it has any).
- Amounts are plain integers, the coinbase reward never halves, and there are no fees.
- P2P trusts peers' message *sizes* (no rate limiting / DoS protection) — another
  reason everything binds to localhost.

## Safety properties

- Both servers bind to `127.0.0.1` — nothing is reachable from other machines.
- Outbound p2p connections happen only for peers you explicitly pass via `PEERS` or
  `POST /peers`; there is no peer discovery.
- No external network requests, no telemetry, no filesystem access outside the
  project directory (wallet keys live in `./wallets/`).
- Proof of *Stake*, not work: the minting loop is one hash per second, not mining.

## Scripts

```sh
npm run dev        # start a node (reads env vars above)
npm run typecheck  # strict TypeScript check, no emit
```

Requires Node ≥ 22.6 (runs TypeScript directly via type stripping — no build step).
