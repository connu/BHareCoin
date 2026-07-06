# The naivechain-ts Lectures

You built the first six steps of this blockchain by hand — blocks, hashing, the
chain, validation, and fork choice. Then we built the rest in one go. These notes
are the lectures I would have given for everything after that, written to be read
**next to the code**. Open the file being discussed in your editor as you read;
every lecture ends with exercises, and the exercises are where the learning is.

Read them in order. Each one builds on the last, exactly as the code does.

| # | Lecture | Code it explains |
|---|---------|------------------|
| 1 | [Foundations, revisited](01-foundations.md) | `block.ts`, `blockchain.ts` (the parts you built) |
| 2 | [Proof of Stake](02-proof-of-stake.md) | `pos.ts`, minting + difficulty in `blockchain.ts` |
| 3 | [Keys and signatures](03-keys-and-signatures.md) | `crypto.ts` |
| 4 | [Transactions and the UTXO model](04-transactions.md) | `transaction.ts` |
| 5 | [Wallets and the transaction pool](05-wallets-and-pool.md) | `wallet.ts`, `transactionPool.ts` |
| 6 | [Peer-to-peer networking](06-networking.md) | `p2p.ts` |
| 7 | [The API and the explorer](07-api-and-ui.md) | `http.ts`, `public/index.html`, `main.ts` |
| 8 | [What's broken on purpose](08-limitations-and-exercises.md) | everything |
| 9 | [The synthetic economy](09-synthetic-economy.md) | `monetary.ts`, `economics.ts`, `simulator.ts` |
| 10 | [Markets and AMMs](10-markets-and-amms.md) | `amm.ts`, `ledger.ts`, typed transactions |

---

## Lab 0: drive the thing first

Theory sticks better when you've seen the machine run. Before lecture 1, do this.

**1. Start the full economy demo** (if you haven't):

```sh
SIM=1 npm run dev
```

Open http://127.0.0.1:3001. You are looking at a live synthetic economy through
a tabbed dashboard. The node mints blocks (Proof-of-Stake lottery, once per
second), and once its Treasury has funds it auto-seeds ten synthetic actors and
starts an agent-based economy. Watch the **Dashboard** tab: money supply
climbing, block time settling near target, fees flowing, transaction volume
pulsing. Then the **Economy** tab: a Lorenz curve and Gini coefficient of wealth
inequality, a rich list, the halving issuance schedule. The **Explorer** tab has
the raw blocks (expand one — that JSON is the actual block, nothing hidden); the
**God Mode** tab drives it all (minting, simulator, faucet). For a quieter start
with no simulated economy, use `MINT=1 npm run dev` instead.

Lectures 2 and 9 explain everything on these charts; don't worry if the terms
are unfamiliar yet — just get a feel for the machine moving.

**2. Start a second node in a new terminal:**

```sh
HTTP_PORT=3002 P2P_PORT=6002 PEERS=ws://127.0.0.1:6001 npm run dev
```

Open http://127.0.0.1:3002 next to the first page. Within a couple of seconds
node 2 has the same chain — it asked node 1 for its latest block, realized it was
behind, requested the whole chain, validated **every block and every transaction
from genesis**, and adopted it. It keeps following as node 1 mints.

**3. Move some money.** Copy node 2's address (top of its page). In node 1's UI,
paste it into *send coins*, amount `10`, send. Now watch closely, on both pages:

- the transaction appears in **both** pools (it was gossiped),
- a few seconds later a new block includes it and both pools drain,
- node 2's balance becomes 10.

That round trip — sign, gossip, mint, validate, settle — is the entire subject of
lectures 3 through 6.

**4. Break something.** Stop node 1 (Ctrl-C) and start it again *without* `MINT=1`
and *without* peers. Its chain is back to genesis — the chain lives in memory.
Now connect it to node 2 (UI → peers → `ws://127.0.0.1:6002`): it re-syncs
everything back from its peer. A node's chain is disposable; the *network's*
chain survives. Then turn minting on from the UI on **both** nodes and let them
race — both win blocks, occasionally at the same height, and cumulative
difficulty settles who wins those ties.

When you've seen all that with your own eyes, go read lecture 1.
