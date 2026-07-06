# Lecture 0 — Welcome: what this is and how to study it

Hello, and welcome. Over the next fourteen lectures we are going to read an
entire blockchain, line by line, and understand *everything* in it — and I do
mean everything, because this codebase was built to be read. You need **zero
prior knowledge**. Not of blockchains, not of Rust, not of cryptography, not
of markets. Every idea is introduced the moment you need it, from the ground
up.

## What you are looking at

`rustchain` is a small but complete blockchain written in Rust, about 4,400
lines including tests. It is not a toy in the sense of being fake — it has
real cryptographic signatures, real consensus, real peer-to-peer networking —
but it *is* a laboratory: everything runs on your own machine, parameters are
deliberately small so you can watch things happen in minutes instead of
years, and there is a "god mode" for creating money that no real chain would
ever have.

On top of the blockchain sits a **synthetic economy**: two assets (COIN and
TOKEN), two marketplaces where they trade against each other (an automated
market maker and a limit order book), a population of ten robot actors with
different wealth and personalities who trade all day, and a dashboard where
you can watch prices, fees, and wealth inequality evolve in real time.

The point of the whole project is a single idea worth internalizing early:

> **A blockchain is a machine for getting thousands of strangers, who do not
> trust each other, to agree on the contents of one shared ledger.**

Every module we read is one piece of that machine.

## See it run first (five minutes)

Theory sticks better once you've seen the thing alive. If you have Rust
installed (get it from [rustup.rs](https://rustup.rs) — one command), run:

```sh
SIM=1 cargo run --release
```

Then open <http://127.0.0.1:3001> in a browser. Within a couple of minutes
you will see: blocks being minted every ~10 seconds, a money supply growing
and then *halving* its growth rate at block 50, ten actors trading, a token
price wandering around on two different markets, and a Gini coefficient
(a measure of inequality) drifting as wealth concentrates and disperses.

Everything you see on that dashboard is explained in these lectures.

## The syllabus

The lectures build on each other; read them in order.

| # | Lecture | Source files | You will learn |
|---|---------|--------------|----------------|
| 1 | [What is a blockchain?](01-what-is-a-blockchain.md) | — | The problem, the solution, the vocabulary |
| 2 | [Just enough Rust](02-rust-primer.md) | — | Every Rust feature this codebase uses |
| 3 | [Hashes and signatures](03-hashing-and-signatures.md) | `crypto.rs` | The two cryptographic tools everything rests on |
| 4 | [Blocks and the chain](04-blocks-and-the-chain.md) | `block.rs`, parts of `blockchain.rs` | Why blocks are chained by hashes; the genesis block |
| 5 | [Proof of Stake](05-proof-of-stake.md) | `pos.rs`, `blockchain.rs` | Who gets to write the next block, and the difficulty thermostat |
| 6 | [Monetary policy](06-monetary-policy.md) | `monetary.rs` | Where money comes from; halvings and the hard cap |
| 7 | [Transactions and the UTXO model](07-transactions-utxo.md) | `transaction.rs` | How ownership and payment actually work |
| 8 | [The ledger state machine](08-the-ledger.md) | `ledger.rs`, `mempool.rs` | The single function that *is* the protocol |
| 9 | [The AMM](09-the-amm.md) | `amm.rs` | A marketplace with no counterparty: x·y = k |
| 10 | [The limit order book](10-the-order-book.md) | `orderbook.rs` | The other marketplace: name your price and wait |
| 11 | [Wallets](11-wallets.md) | `wallet.rs` | How transactions get built and signed |
| 12 | [Networking and consensus](12-networking-and-consensus.md) | `p2p.rs`, `storage.rs` | Gossip, sync, and fork choice |
| 13 | [The running node](13-the-node.md) | `node.rs`, `main.rs`, `http.rs` | Wiring it all into one program |
| 14 | [The synthetic economy](14-the-economy.md) | `economics.rs`, `simulator.rs` | Measuring an economy; the robot actors |

Lectures 1 and 2 have no code. Lecture 1 gives you the mental model of a
blockchain; lecture 2 gives you a reading knowledge of Rust. If you already
know one of the two, skip the corresponding lecture — but *only* if you
really know it. Everything after that follows the data: from a single hash,
up through blocks, consensus, money, transactions, markets, and finally the
living economy.

## How to study

- **Keep the source open next to the lecture.** The lectures quote the
  important code, but the real text is the code itself, and it is heavily
  commented. Every file lives in `src/`.
- **Run the tests.** `cargo test` runs 31 tests in `tests/` and inside the
  modules. Tests are executable claims about how the system behaves; when a
  lecture says "escrow always covers the fills," there is a test asserting
  exactly that.
- **Poke the API.** The node speaks plain JSON over HTTP. `curl
  http://127.0.0.1:3001/economics | python3 -m json.tool` is a perfectly
  good study aid.
- **Break things.** Change a constant, rerun, watch what happens. The chain
  file and wallets live under `data/` and `wallets/`; delete them to start
  fresh.

## One warning, honestly given

This is **not production software**, and studying it will also teach you
why: there is no slashing (no punishment for cheating validators), no
finality (blocks can always in principle be reorganized), the cryptographic
parameters are fine but the economic ones are trivially small, and it only
listens on localhost. Real chains are this, plus a decade of hardening.
The *ideas*, however, are the real ideas.

Let's begin. → [Lecture 1: What is a blockchain?](01-what-is-a-blockchain.md)
