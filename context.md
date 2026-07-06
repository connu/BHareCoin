# Project Context

A working notebook for `naivechain-ts` — what it is, how it's built, and the
history of how it got here. If you're picking this up fresh, read this first,
then `README.md` (how to run it) and `docs/` (the lecture series).

## One-line

An educational Proof-of-Stake blockchain in TypeScript that grew into a
**synthetic macroeconomics laboratory**: a UTXO ledger with a fee market,
algorithmic monetary policy, an agent-based economy, an AMM decentralized
exchange, and a live analytics dashboard — all local, all inspectable.

## What it is (and isn't)

- **Is:** a teaching-first, from-scratch blockchain that leans into being a
  *closed synthetic economy* to demonstrate things real chains can't observe
  cheaply — live wealth inequality, an autonomous market, monetary policy you
  can watch bend.
- **Isn't:** production software. It is not secure enough for real money, and
  says so everywhere. Simplifications are deliberate and documented (see
  `docs/08-limitations-and-exercises.md`).

## Guarantees (safety)

Localhost-only (`127.0.0.1` for both HTTP and p2p), no external network
requests, no peer discovery (peers only when explicitly added), the dashboard
is fully self-contained (inline SVG, no CDN), and all keys/chain data stay under
the project dir (`wallets/`, `data/`, both gitignored). Only dependency is `ws`;
all crypto is Node's built-in `node:crypto`.

## Architecture (src/, ~3000 LOC)

| File | Role |
|------|------|
| `crypto.ts` | SHA-256, secp256k1 keys, ECDSA sign/verify |
| `block.ts` | Block shape, hashing, structure validation |
| `pos.ts` | Proof-of-Stake staking lottery + timing constants |
| `monetary.ts` | Block subsidy, halving schedule, hard cap |
| `transaction.ts` | Multi-asset UTXO, typed txs, coinbase, fees, transfer validation |
| `amm.ts` | Constant-product AMM: pool math, swap/liquidity validation |
| `ledger.ts` | `LedgerState` (UTXOs + pool + LP shares) + the state transition |
| `transactionPool.ts` | Mempool of pending txs |
| `wallet.ts` | Keys, per-asset balances, builds/signs all tx kinds |
| `blockchain.ts` | Chain, validation, fork choice, minting, ledger state |
| `economics.ts` | Analytics: supply, Gini, Lorenz, velocity, market price/volume |
| `simulator.ts` | Agent-based economy: synthetic actors that transact and trade |
| `storage.ts` | Persist block log to disk (re-validated on load) |
| `p2p.ts` | Websocket gossip: sync blocks + pool with explicit peers |
| `http.ts` | REST API + serves the dashboard |
| `main.ts` | Wiring: config, persistence, minting loop, simulator tick |
| `public/index.html` | Tabbed dashboard (Dashboard/Market/Economy/Explorer/Wallet/God Mode) |
| `test/*.test.ts` | Committed suite (`npm test`, node's runner) |
| `docs/*.md` | 10-lecture teaching series |

## Key design ideas (the transferable ones)

- **State = fold(transition, log).** The whole ledger (UTXOs + AMM pool + LP
  shares) is rebuilt by replaying blocks from genesis — which is also how peers
  sync and how disk-load works. `ledger.processTransactions` is that transition.
- **Verify, don't trust.** Every stored value (block hash, tx id, minter
  balance, coinbase amount) is recomputed by every node; signatures authorise
  spending; nothing enters state unvalidated.
- **Commit, then prove.** Hashes/ids can't contain the signatures that sign
  them — recurs for blocks, transactions, and AMM swap params.
- **Fork choice = most cumulative difficulty**, not longest chain.
- **AMM txs are a UTXO/account hybrid** — inputs & change are signed UTXO;
  received amount & LP shares are protocol-derived. Applied in-order per block
  (where MEV would live).
- **Conservation identity:** total COIN == cumulative block subsidy, always
  (fees move coins, they never mint; pool-locked COIN still counts).

## How to run

```sh
npm install
SIM=1 npm run dev     # full economy demo → http://127.0.0.1:3001
npm test              # committed test suite
npm run typecheck     # strict TS, no build step (Node runs .ts directly)
```

Env vars: `HTTP_PORT`, `P2P_PORT`, `PEERS`, `MINT`, `SIM`, `PERSIST`,
`WALLET_FILE`, `SIM_DIR`, `CHAIN_FILE` (see README table).

## Verification approach

Beyond typecheck + `npm test` (19 tests): a two-node script proves consensus
(incl. AMM state) replays identically across nodes; a restart script proves
persistence; a Playwright script drives the real dashboard in headless Chromium
(charts render, a UI swap mines and moves the price, zero console errors).
Verification scripts live in the session scratchpad, not the repo.

---

## Session log

### Session 1 — Foundations (block → step 6)
Built incrementally, teaching-first: project setup, `Block` class, SHA-256
hashing, the `Blockchain` class, chain validation, `addBlock`/`replaceChain`
with a (then) longest-chain fork choice. Established the tsconfig quirks
(`erasableSyntaxOnly`, explicit `"types": ["node"]`) and the "verify, don't
trust" mantra.

### Session 2 — Full build-out + lectures
Completed the stack in one pass: Proof-of-Stake minting + difficulty
thermostat + cumulative-difficulty fork choice, UTXO transactions, wallets,
ECDSA signatures, the mempool, p2p gossip networking, REST API, and a browser
explorer/wallet UI. Then wrote `docs/` lectures 1–8 as the teaching series that
would have accompanied a step-by-step build. Verified with a two-node e2e test.

### Session 3 — Synthetic economy lab
Turned it into a finance-portfolio piece: transaction **fees** + a fee market,
**halving monetary policy** toward a hard cap, an **agent-based economy
simulator** (10 weighted actors), live **Gini/Lorenz/velocity** analytics, a
**god-mode faucet**, and a multi-tab **analytics dashboard** with inline-SVG
charts. Added `docs/09` (the synthetic-economy lecture). Fixed a broken
block-time chart (genesis-dated first interval). Verified in a real browser.

### Session 4 — UX fix + DeFi flagship
- **UX:** made every shortened address click-to-copy and added a "Send to
  actor" dropdown (you couldn't previously get a full address out of the UI).
- **Flagship (planned + approved):** a **token + constant-product AMM DEX**.
  Added multi-asset UTXO, typed transactions, `amm.ts`, `ledger.ts`
  (`LedgerState`), per-asset conservation, AMM tx builders in the wallet,
  arbitrage behavior in the simulator, market analytics, the **Market**
  dashboard tab, and market REST routes.
- **Hardening:** on-disk **persistence** (`storage.ts`, re-validated on load)
  and a **committed test suite** (`test/`, 19 tests).
- **Docs:** `docs/10-markets-and-amms.md` (AMMs, impermanent loss, arbitrage as
  oracle, MEV).
- **Verified:** typecheck, `npm test`, two-node AMM sync, persistence
  round-trip, browser Markets swap.
- **Deferred (next flagship):** consensus depth — minter block signatures →
  slashing → checkpoint finality (scoped but not built, to keep this flagship
  deep rather than diluted).

## Ideas / next steps

- **Consensus depth** (the deferred flagship): sign blocks by minter, detect
  double-signing, slash, add checkpoint finality.
- **Rational agents:** give simulator actors utility-driven behavior (spend/save
  by wealth) — turns the flow model into a behavioral experiment.
- **Policy sandbox:** live knobs for tail emission, demurrage, a wealth tax;
  watch Gini respond.
- **Second pool / CPI:** a TOKEN2 + triangular arbitrage, or a merchant pricing
  goods to compute a price level (real vs nominal).
- **Data export:** CSV/JSON of a run for analysis in Python/Excel.
