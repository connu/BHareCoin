# Lecture 1 — What is a blockchain?

No code in this lecture. Before we read a single line of Rust, you need the
mental model. Take your time here; every later lecture assumes it.

## 1. Start with a ledger

Forget computers for a moment. A **ledger** is just a list of who owns what,
kept up to date by recording every change. A bank keeps one: "Alice has 100.
Alice pays Bob 30. Now Alice has 70 and Bob has 30." The ledger *is* the
money — your bank balance is nothing but an entry in the bank's ledger.

This works because everyone trusts the bank to keep the ledger honestly: not
to erase entries, not to invent money, not to let Alice spend the same 30
twice.

Now ask the question that started this whole field:

> **Could a group of strangers keep a shared ledger with no bank — no
> trusted party at all — and still be sure nobody cheats?**

That is the problem a blockchain solves. Everything else — coins, tokens,
mining, wallets — is machinery in service of that one goal.

## 2. Why it's hard

Suppose a thousand strangers each keep their own copy of the ledger, and
announce new entries to each other over the internet. Three problems appear
immediately:

**Problem 1 — Forgery.** If I announce "Alice pays me 30," how does anyone
know Alice actually agreed? We need unforgeable signatures. (Solved by
*digital signatures* — Lecture 3.)

**Problem 2 — Double spending.** Alice has 30. She tells half the network
"I pay Bob 30" and the other half "I pay Carol 30." Both messages are
validly signed! Each half accepts a different entry, and now the thousand
copies of the ledger *disagree*. We need everyone to agree on the **order**
of entries, so exactly one of those two spends comes first (and the second
is rejected as spending money that's already gone).

**Problem 3 — Rewriting history.** Even if everyone agrees today, what stops
someone next week from quietly circulating an edited history in which they
never made that payment? We need history to be **tamper-evident**: any
edit, however small, must be glaringly detectable.

## 3. The blockchain answer, piece by piece

### Blocks: batch the entries

Instead of agreeing on entries one at a time (a thousand times a second),
batch them. Every ~10 seconds, someone bundles the recent transactions into
a **block** and proposes it to the network. Agreement now only has to happen
once per block.

### The chain: make history tamper-evident

Here is the single most important trick, and it's beautifully simple. A
**hash function** (Lecture 3 covers it properly) takes any data and produces
a short fingerprint — 64 hex characters — with the property that changing
even one bit of the data completely changes the fingerprint, and nobody can
find two different inputs with the same fingerprint.

Every block contains, as one of its fields, **the hash of the previous
block**. Block 100 contains the fingerprint of block 99, which contains the
fingerprint of block 98, and so on back to the very first block (the
**genesis block**, which is hard-coded into the software itself).

Now try to tamper with history. You edit a transaction in block 50. Block
50's contents changed, so its hash changed. But block 51 recorded block 50's
*old* hash — so block 51 no longer points at your edited block 50. To hide
that, you must rewrite block 51 too... whose hash then changes, breaking
block 52. **Editing anything in the past forces you to rewrite every block
after it.** History isn't just recorded; it's interlocked.

That interlocking is the "chain" in blockchain, and it's why we can hand a
complete stranger our entire history: they can *verify* every link
themselves rather than *trusting* us. You'll see this codebase re-verify the
entire chain from scratch every time it loads one — even its own saved file.

### Consensus: who writes the next block?

We still need to pick, every ~10 seconds, *one* participant to write the
next block — otherwise everyone proposes conflicting blocks at once. And the
selection must be fair and impossible to hijack. Two famous approaches:

- **Proof of Work** (Bitcoin): whoever solves a brutally expensive
  computational puzzle first wins the right. Attackers must out-compute the
  entire honest world.
- **Proof of Stake** (this project, and modern Ethereum): a lottery where
  your chance of winning is proportional to how many coins you own — your
  "stake." Attackers must out-*own* the honest world. Enormously less
  energy, some new subtleties. Lecture 5 shows the actual lottery, and it
  fits in one line of math.

The winner is called the **minter** here (Bitcoin says "miner," Ethereum
says "validator" — same role). As payment for the service, the protocol
lets the minter's block include one special transaction paying themselves
brand-new coins. **That is where money comes from.** Nobody prints it; the
protocol mints it, on a fixed public schedule (Lecture 6).

### Forks: when agreement briefly fails

Sometimes two minters win the lottery in the same second and the network
temporarily splits between two competing histories — a **fork**. The rule
for healing is mechanical: every node prefers the chain that represents the
most accumulated (stake-weighted) difficulty, and switches to it when it
sees one. Minority branches wither. Lecture 12 covers this "fork choice"
rule and why "heaviest," not "longest," is the right measure.

### Verify, don't trust

One phrase summarizes the whole culture of blockchain software, and you will
see it enforced in every module of this codebase:

> **Never believe anything a peer tells you. Check it yourself.**

When a node receives a block, it re-checks *everything*: the hashes, the
lottery win, every signature on every transaction, every balance. A block
that fails any check is simply dropped. Honest nodes converge because they
all run the same checks on the same data — agreement emerges from shared
rules, not from authority.

## 4. What this particular blockchain contains

The ledger in `rustchain` tracks more than balances. Its shared state is:

- **Two assets.** COIN — the native money, created by block rewards, used
  for fees and staking. TOKEN — a second asset with a fixed maximum supply
  of 1,000,000, existing so there is something to *trade*.
- **An AMM pool** — an "automated market maker," a pot of COIN and TOKEN
  that anyone can trade against at a formula-determined price (Lecture 9).
  This is how Uniswap works on Ethereum.
- **A limit order book** — the classic stock-exchange mechanism: "I'll buy
  40 TOKEN at 0.95 COIN each, and I'll wait until someone takes it"
  (Lecture 10).

Both marketplaces live *inside* the ledger — trades are transactions,
validated and replayed by every node, so all thousand strangers agree not
just on who owns what but on the state of both markets, down to the last
integer.

And because this is a laboratory, a **simulator** populates the world with
ten robot actors — a Whale, an Exchange, a Merchant, retail traders — who
pay each other, arbitrage the two markets, and place and cancel orders, so
the economy has a pulse worth measuring (Lecture 14).

## 5. Vocabulary you now own

| Term | Meaning |
|------|---------|
| Ledger | The shared record of who owns what |
| Transaction (tx) | One signed change to the ledger |
| Block | A batch of transactions plus a header, added ~every 10s |
| Hash | A short tamper-evident fingerprint of any data |
| Chain | Blocks linked each-to-previous by hash, making history interlocked |
| Genesis block | The hard-coded first block everyone starts from |
| Node | One computer running the software, holding a full copy of everything |
| Minter | The lottery winner who writes the next block (miner/validator) |
| Proof of Stake | Consensus lottery weighted by coin ownership |
| Block reward / subsidy | New coins the protocol pays the minter |
| Fee | Existing coins a transaction pays the minter to be included |
| Double spend | Spending the same money twice — the attack consensus exists to prevent |
| Fork | Two competing versions of recent history; resolved by fork choice |
| Mempool | A node's waiting room of valid transactions not yet in a block |

Don't memorize the table — it will all come up again, attached to real code.

---

Next, the other prerequisite: the language. →
[Lecture 2: Just enough Rust](02-rust-primer.md)
