# Lecture 11 — Wallets: building and signing transactions (`wallet.rs`)

Everything so far has been the *verifier's* side: rules that reject bad
transactions. This lecture switches chairs to the *author's* side. A
**wallet** is the machinery that turns an intention — "pay Bob 30" — into a
transaction that satisfies every rule from Lectures 7–10.

Clear one misconception first: **a wallet holds no money.** The money is in
the ledger, replicated on every node. A wallet holds exactly one secret:

```rust
pub struct Wallet {
    private_key: String,
    address: String,       // derived from the key — cached convenience
}
```

That's it. Lose the key, and your coins still exist — tagged to an address
nobody can sign for, unspendable until the heat death of the universe.
"Not your keys, not your coins" is literally the data model.

## 1. Opening a wallet

```rust
pub fn open(key_file: &Path) -> std::io::Result<Wallet>
```

If the file exists, read the 64-hex-char key (validating its shape and
refusing to proceed otherwise — a corrupted key file should fail loudly,
not create a mystery identity). If not, generate a fresh key (Lecture 3)
and save it. Every node has one wallet (`wallets/wallet-<port>.key`), and
the simulator opens ten more for its actors. Note the fields are private —
nothing outside this module can touch the key; even signing happens only
inside `assemble`.

Your balance is a *query*, not a stored value:

```rust
pub fn balance(&self, unspent_tx_outs: &[UnspentTxOut], asset_id: Asset) -> u64 {
    get_balance(&self.address, unspent_tx_outs, asset_id)  // sum my coins of this asset
}
```

## 2. The three universal steps

Every builder in this file — transfer, swap, liquidity, orders — runs the
same pipeline. Learn it once:

### Step 1: coin selection (`select`)

To pay 30 when you own coins of 12, 8, 25, and 5: gather coins until they
cover the target.

```rust
fn select(&self, utxos, asset_id, target, spent) -> Option<(Vec<UnspentTxOut>, u64)>
```

It walks *your* coins of *that asset*, accumulating until `gathered >=
target`, returning the picked coins and the total — or `None` if you're
short (which is how every builder reports "insufficient balance": no
transaction gets built at all).

Note the `spent` parameter, fed by `pending_spent(mempool)`: coins that
*pending* transactions already reference are off-limits. Without this, two
quick sends would both grab your biggest coin — the second becoming an
accidental double-spend the mempool would reject. The wallet keeps promises
it has already broadcast.

### Step 2: change

Selected 12 + 25 = 37 to pay 30 with fee 2? Then output 30 to the
recipient and **5 back to yourself**. Inputs are consumed whole (Lecture
7); anything you don't explicitly reclaim becomes fee. From
`create_transaction`:

```rust
let (picked, gathered) = self.select(utxos, Asset::Coin, amount + fee, &spent)?;
let change = gathered - amount - fee;
if change > 0 {
    tx_outs.push(TxOut::new(&self.address, change, Asset::Coin));
}
```

(The fee is *created by not claiming* — there's no fee field to fill in.
For TOKEN transfers, the builder selects TOKEN for the payment and,
separately, COIN for the fee, because fees are COIN-only and TOKEN must
balance exactly.)

### Step 3: assemble — id, then sign (`assemble`)

```rust
let mut tx = Transaction { id: String::new(), tx_ins: unsigned, tx_outs, kind };
tx.id = get_transaction_id(&tx);
for tx_in in &mut tx.tx_ins {
    tx_in.signature = sign_message(&self.private_key, &tx.id);
}
```

Order is everything, and it's Lecture 7 §3 in motion: build with empty
signatures → compute the id over inputs + outputs + kind → sign *the id*
into each input. Commit, then prove.

## 3. The typed builders: mirror images of the validators

Each market operation's builder constructs exactly what its validator
demands — reading them side by side is a great exercise.

**`create_swap`** — pre-computes the expected output with the *same*
`get_swap_output` the consensus uses, then derives the slippage floor:

```rust
let min_amount_out = expected_out * (10_000 - slippage_bps) / 10_000;
```

"I expect 160 TOKEN; with 2% tolerance, reject me below 156." The wallet
chooses the bound; consensus enforces it (Lecture 9 §4).

**`create_add_liquidity`** — computes the COIN side *from the current pool
ratio* (the validator will re-derive and insist), selects both assets, adds
per-asset change. For an empty pool, the caller must supply `initial_coin`
— someone has to pick the first price.

**`create_place_order`** — buys select `coin_escrow(amount, price_milli)`
of COIN; sells select `amount` TOKEN. Exactly the ceiled escrow, exactly
the validator's demand (Lecture 10 §3).

**`create_remove_liquidity`, `create_cancel_order`, `create_issue`** — the
three operations whose payout is entirely protocol-derived, so their signed
part carries no value. They share one helper:

```rust
/// A COIN input returned to the sender in full — authenticates operations
/// whose real payout is protocol-derived.
fn coin_anchor(&self, utxos, mempool) -> Option<(Vec<UnspentTxOut>, Vec<TxOut>)> {
    let (inputs, gathered) = self.select(utxos, Asset::Coin, 1, &spent)?;
    let tx_outs = vec![TxOut::new(&self.address, gathered, Asset::Coin)];
    Some((inputs, tx_outs))
}
```

Grab any COIN (target: 1), return every bit of it to yourself. Zero value
moves — but now there's an input to sign, hence a provable sender, hence
authorization. One amusing consequence: you need *at least one COIN* to
cancel an order or withdraw liquidity. Identity, in a UTXO system, is
something you demonstrate by spending.

Also note `create_cancel_order` checks `book.find(order_id)?.owner ==
self.address` before bothering — a courtesy pre-check. The *validator* is
the enforcement; the wallet just avoids building doomed transactions.

## 4. Wallet lies vs. protocol truth

A recurring theme is now fully visible. The wallet is **untrusted client
software** — nothing it does is load-bearing for anyone else's safety:

| Wallet does (convenience) | Protocol checks (enforcement) |
|---|---|
| Selects unspent coins | Rejects inputs not in the UTXO set |
| Computes change | Conservation per asset; gap = fee |
| Matches the pool ratio | Re-derives it; rejects mismatch |
| Escrows the ceiled amount | Requires net input == escrow exactly |
| Pre-checks order ownership | `NotOrderOwner` on signature mismatch |

You could write a malicious wallet that lies in every builder — and every
lie would bounce off a validator from Lectures 7–10. That's the whole
trust model of blockchain clients: *the network doesn't need your software
to be honest, only its own rules to be complete.*

Finally, `Identity` at the bottom of the file is the test-suite's
lightweight wallet — a keypair plus `build_tx` that assembles and signs
from explicit inputs, letting tests hand-craft any transaction (including
deliberately invalid ones) without touching the filesystem.

→ [Lecture 12: Networking and consensus](12-networking-and-consensus.md)
