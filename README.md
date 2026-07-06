# naivechain-ts — a synthetic economy lab

An educational Proof-of-Stake blockchain built from scratch in TypeScript, inspired by
[Naivecoin](https://lhartikk.github.io/) / NaivecoinStake — then taken further into a
**synthetic macroeconomics laboratory**. Because it's a self-contained toy economy
with no real money, it can do things production chains cannot: spin up a population of
autonomous economic actors, run a god-mode treasury faucet, and compute live wealth
inequality — turning a blockchain into an instrument for *watching* economics happen.

IE. 
▎ A blockchain built to be an instrument for watching economics happen. Because it's a closed synthetic economy with no real money, it can do what production chains can't: populate itself with a cast of autonomous economic actors, run a god-mode central-bank treasury, and compute wealth inequality (Gini/Lorenz), money velocity, and AMM price discovery live. Under the hood it's a genuine Proof-of-Stake chain — stake-weighted minting, cumulative-difficulty fork choice, a multi-asset UTXO ledger with a fee market and a constant-product decentralized exchange — with on-disk persistence, a committed test suite, and a ten-lecture teaching series. TypeScript, Node built-ins only, fully local.

Everything runs locally, binds to `127.0.0.1` only, never dials a peer you didn't
explicitly add, makes zero external network requests, and uses no dependencies except
[`ws`](https://github.com/websockets/ws) (all cryptography is Node's built-in
`node:crypto`).

**This is a learning project. Nothing about it is secure enough for real money.**

## What's in it

- **Proof-of-Stake consensus** — a stake-weighted minting lottery with a
  self-adjusting difficulty thermostat and cumulative-difficulty fork choice.
- **UTXO ledger with a fee market** — transactions pay fees; minters collect them;
  higher fees buy priority.
- **Algorithmic monetary policy** — a fixed subsidy that *halves* on a schedule,
  driving supply toward a hard cap (Bitcoin-style disinflation you can watch bend).
- **A token + an AMM decentralized exchange** — a second asset trades against COIN in
  a constant-product liquidity pool (Uniswap-style `x·y=k`), with live **price
  discovery**, slippage, a 0.3% LP fee, and slippage-protected swaps.
- **An agent-based economy simulator** — a cast of synthetic actors (a whale, an
  exchange, a merchant, retail users) that autonomously transact *and trade*, with
  arbitrageurs that keep the pool price tracking a drifting fair value.
- **A live economic dashboard** — money supply, block time, fee revenue, transaction
  volume, a **Lorenz curve + Gini coefficient** of wealth inequality, a rich list, the
  issuance schedule, difficulty, and a **live TOKEN price chart** — all as interactive
  inline-SVG charts.
- **On-disk persistence** — the chain survives restarts (fully re-validated on load),
  so a market can run for a long time and be revisited.
- **A committed test suite** (`npm test`, Node's built-in runner) covering AMM
  invariants, per-asset conservation, the coinbase, staking, the supply identity, and
  persistence.
- **God-mode tools** — a treasury faucet, a token minter, minting/simulator controls,
  and an intensity dial, all things a real chain has no business having.

## Quick start — the one-command economy demo

```sh
npm install
SIM=1 npm run dev
```

Then open **http://127.0.0.1:3001**. The node starts minting, and once the treasury
has funds it automatically seeds ten synthetic actors and starts the economy
simulator. Within a minute you're watching a live economy: supply climbing, fees
flowing, wealth spreading from the treasury to a whale, an exchange and retail users,
and the Gini coefficient settling. Everything is driven from the tabbed dashboard.

For a quieter start (just a minting node, no simulated economy):

```sh
MINT=1 npm run dev
```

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
| `SIM`         | off                        | `1` = boot the full economy demo (mint + auto-seed + simulate + trade) |
| `PERSIST`     | on                         | `0` = disable saving/loading the chain to disk |
| `WALLET_FILE` | `wallets/wallet-<HTTP_PORT>.key` | Private key (the node's Treasury)  |
| `SIM_DIR`     | `wallets/sim-<HTTP_PORT>`  | Directory for the synthetic actors' keys |
| `CHAIN_FILE`  | `data/chain-<HTTP_PORT>.json` | Where the chain is persisted          |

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
| POST   | `/transactions`     | `{"address": "...", "amount": 5, "fee": 1}` — send coins |
| GET    | `/economics`        | Live snapshot: supply, Gini, velocity, issuance, fees… |
| GET    | `/history`          | Time series for the charts (supply, fees, block time…) |
| GET    | `/richlist`         | Largest balances, labelled with actor names    |
| GET    | `/lorenz`           | Lorenz-curve points (wealth-inequality plot)   |
| GET    | `/market`           | AMM pool: spot price, reserves, LP shares, token supply |
| GET    | `/market/history`   | Price + trade-volume series for the chart      |
| POST   | `/swap`             | `{"assetIn":"COIN"\|"TOKEN","amountIn":N}` — trade against the pool |
| POST   | `/liquidity`        | `{"action":"add","amountToken":N,"initialCoin":N}` / `{"action":"remove","shares":N}` |
| POST   | `/token/issue`      | `{"amount":N}` — mint TOKEN (god-mode, capped)  |
| GET    | `/minter`           | Minting status                                 |
| POST   | `/minter/start`     | Start the Proof-of-Stake minting loop          |
| POST   | `/minter/stop`      | Stop it                                        |
| GET    | `/sim`              | Simulator status + synthetic actor balances    |
| POST   | `/sim/start`        | Start the agent-based economy simulator        |
| POST   | `/sim/stop`         | Stop it                                        |
| POST   | `/sim/seed`         | Distribute treasury funds to the actors        |
| POST   | `/sim/intensity`    | `{"intensity": 5}` — transfers attempted per second |
| POST   | `/faucet`           | `{"address": "...", "amount": 100}` — treasury distributes coins (synthetic) |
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
  monetary.ts         Monetary policy: block subsidy, halving schedule, hard cap
  transaction.ts      Multi-asset UTXO: TxIn/TxOut, typed txs, coinbase, fees, validation
  amm.ts              Constant-product AMM: pool math, swap/liquidity validation
  ledger.ts           LedgerState (UTXOs + pool + LP shares) and the state transition
  transactionPool.ts  Pending transactions awaiting inclusion in a block
  wallet.ts           Keys, per-asset balances, building + signing all tx kinds
  blockchain.ts       The chain: validation, fork choice, minting, ledger state
  economics.ts        Analytics: supply, Gini, Lorenz, velocity, market price/volume
  simulator.ts        Agent-based economy: synthetic actors that transact and trade
  storage.ts          Persist the block log to disk (re-validated on load)
  p2p.ts              Websocket gossip: sync blocks and pool with explicit peers
  http.ts             REST API + serves the UI
  main.ts             Wiring: config, persistence, minting loop, simulator tick, startup
public/
  index.html          Self-contained tabbed dashboard: dashboard, market, economy, explorer, wallet, god mode
test/
  *.test.ts           Committed test suite (node --test): AMM, conservation, staking, persistence
```

### How a coin moves (the whole system in one paragraph)

Your wallet holds a private key; your **address** is the matching public key. The
ledger is not account balances but **UTXOs** — unspent transaction outputs, like
banknotes made out to an address. To pay someone, your wallet picks enough of its
notes, signs the transaction id with your private key (proving ownership without
revealing the key), pays the receiver, and returns change to itself. The transaction
gossips into every node's **pool**. Whoever mints the next block sweeps the pool in,
plus a **coinbase** transaction paying themselves the current block subsidy *plus the
fees* of every transaction they included. Every node then independently re-validates
the block, every transaction, and every signature before accepting it — trust nothing,
verify everything.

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

### The synthetic economy (the part production can't do)

A real blockchain is a passive instrument: it waits for real humans to transact and
can only *observe* the economy that emerges. Because this one is a self-contained toy
with no real money, it can **create** an economy and instrument it end to end.

- **Monetary policy** (`monetary.ts`): the block subsidy starts at 50 and halves every
  50 blocks, so the money supply follows a disinflationary curve toward a fixed hard
  cap — the same mechanism as Bitcoin's 21-million limit, compressed so you can watch
  the supply curve bend within a single session. Total supply always equals the
  cumulative subsidy exactly; fees only *move* coins to the minter, they never mint.
- **A fee market**: transactions may leave a fee (inputs − outputs), which the minter
  claims via an enlarged coinbase. Raise the fee to buy priority — scarce blockspace
  acquiring a price, in miniature.
- **Agent-based simulation** (`simulator.ts`): ten synthetic actors — a whale, an
  exchange, a merchant, a fund, and retail users — each hold real keypairs and sign
  real transactions, transacting autonomously with different wealth and activity
  levels. This is the standard *agent-based modelling* technique from computational
  economics, running on a live blockchain.
- **Live inequality analytics** (`economics.ts`): the **Gini coefficient** and
  **Lorenz curve** of the wealth distribution, computed directly from the UTXO set and
  updated every couple of seconds — the kind of measurement that on a real chain
  requires heavy off-chain indexing, here available for free because the whole economy
  is in view. Plus velocity of money, issuance rate, and per-block fee/volume series.

None of this weakens consensus: every synthetic transaction and block is validated by
the identical rules a foreign peer's data faces. The "god mode" is only the power to
*create and fund* participants — never to bypass a single check.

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
- Amounts are plain integers; there is no sub-coin denomination. Fees are flat and
  minter transaction-selection is naive (include everything, no fee-priority sort).
- The simulator's pool is unbounded and there is no minimum fee, so a long-running,
  high-intensity session lets the pool grow (realistic mempool congestion, but
  uncapped).
- P2P trusts peers' message *sizes* (no rate limiting / DoS protection) — another
  reason everything binds to localhost.

## Safety properties

- Both servers bind to `127.0.0.1` — nothing is reachable from other machines.
- Outbound p2p connections happen only for peers you explicitly pass via `PEERS` or
  `POST /peers`; there is no peer discovery.
- No external network requests, no telemetry, no filesystem access outside the
  project directory (all keys — the node's and the synthetic actors' — live in
  `./wallets/`, which is gitignored).
- Proof of *Stake*, not work: the minting loop is one hash per second, not mining.
- The dashboard is fully self-contained — inline SVG charts, no CDN, no external
  scripts, fonts, or images. It never phones home.
- The faucet and simulator are local-only conveniences: the faucet just moves the
  node's own mined balance, and the simulator's actors are ordinary wallets on this
  machine. Neither opens any new network surface.

## Scripts

```sh
npm run dev        # start a node (reads env vars above)
npm test           # run the committed test suite (node --test)
npm run typecheck  # strict TypeScript check, no emit
```

Requires Node ≥ 22.6 (runs TypeScript directly via type stripping — no build step).
