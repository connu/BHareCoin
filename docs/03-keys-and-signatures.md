# Lecture 3 — Keys and Signatures

*Code: `src/crypto.ts`.*

Everything so far protects the *chain*. Nothing yet says who owns a coin or who
may spend it. That requires the most beautiful trick in computer science, so
we're taking our time with this one. Math first, code second — you'll find the
code is short once the math is intuitive.

## The problem

On a network of strangers, you must be able to prove "I authorize spending
*these specific coins* on *this specific transaction*" such that:

- everyone can **verify** the proof,
- nobody can **forge** it,
- and verifying it doesn't leak the ability to make more proofs.

A password fails instantly: to check it, you'd have to know it — and then you
could spend my coins. We need asymmetry: proving must be easy *for me*,
verifying easy *for everyone*, forging impossible *for anyone*.

## One-way streets in mathematics

Some computations are cheap forward and (as far as anyone knows) intractable
backward. You've met one: SHA-256 — easy to compute, no known way to invert.
Public-key cryptography needs a one-way function *with structure*, and ours is
elliptic-curve scalar multiplication:

- There's a publicly known curve (`secp256k1` — the same one Bitcoin and
  Ethereum use) and a publicly known starting point on it, **G**.
- A **private key** is just a number `d` — 256 random bits. Nothing more. Look
  at `generatePrivateKey`: it literally returns 64 hex characters of
  randomness.
- The **public key** is the curve point `Q = d·G` — "add G to itself d times"
  (there's a fast way to do this in ~256 steps, doubling and adding).

Going forward (`d` → `Q`) is instant. Going backward (`Q` → `d`) is the
*elliptic curve discrete logarithm problem*, and the best known attacks on a
256-bit curve need on the order of 2¹²⁸ operations — comfortably never. The
asymmetry of the math becomes the asymmetry of power: `d` can sign, `Q` can
only verify.

An analogy that holds up better than most: mixing paint. Publishing `Q` is
publishing the *mixed color*; `d` is your secret ratio of pigments. Everyone
can see the result; un-mixing is the hard part. (And as with all crypto
analogies — it's the *feel*, not the mechanism.)

Your **address** in this system is simply the public key, compressed: a curve
point is (x, y), but the curve equation means y is determined by x up to a ±
choice, so we store x plus one parity byte — `02` or `03` — giving the 66-hex
addresses you see in the UI (`getPublicKeyFromPrivate`). Real chains usually
take one more step (Bitcoin addresses are a *hash* of the public key, with a
checksum to catch typos); we skip it for transparency.

## Signatures: proving without revealing

An ECDSA signature is a pair of numbers computed from three things: the message
hash, the private key `d`, and a fresh random nonce. The verifier plugs the
signature, the message hash, and the *public* key into a check equation that
balances only if the signature was made with the matching `d`.

The intuition that matters (skip the algebra, keep this):

- The signature is a **statement bound to one exact message**. Change one bit
  of the message and verification fails — because the message hash is inside
  the equation. You cannot lift my signature off one transaction and glue it
  onto another.
- Verifying uses only `Q`. My ability to make signatures never leaves my
  machine. This is what a password could never do.
- **The nonce must never repeat.** Sign two different messages with the same
  nonce and simple algebra extracts your private key. This isn't theoretical:
  Sony signed PlayStation 3 firmware with a constant nonce, and hackers
  recovered the master key. Common beginner mistake #1 in this domain — which
  is why we don't implement ECDSA ourselves: `node:crypto` handles nonces
  correctly. **Never roll your own crypto** isn't gatekeeping; it's scar
  tissue.

In lecture 4 you'll see exactly what gets signed here: the *transaction id*,
which commits to which coins are spent and where they go.

## Now the code — a tour of `crypto.ts`

With the math in place, the file is mostly *plumbing between formats*, because
Node's crypto API speaks standards while our chain speaks raw hex:

- **`generatePrivateKey` / `getPublicKeyFromPrivate`** use Node's ECDH helper
  purely as a convenient secp256k1 calculator: give it `d`, it returns `d·G`
  compressed. (The `padStart(64, '0')` guards the 1-in-256 case where the
  random `d` has leading zero bytes — a classic off-by-rare bug.)
- **`toPrivateKeyObject`** wraps our raw `d` in a **JWK** (JSON Web Key), the
  JSON standard for keys: `d` plus the public point's `x` and `y`, base64url
  encoded. That's just packaging so `crypto.sign` will accept it.
- **`toPublicKeyObject`** is the fun one. Node wants public keys in
  **SPKI/DER** — an ASN.1 binary envelope that says "this is an EC key, curve
  secp256k1, here's the point." That envelope is *identical bytes* for every
  key on the same curve, so we precompute it once (`SPKI_PREFIX_COMPRESSED`)
  and concatenate the 33-byte address onto it. What looks like a magic constant
  is a parsed sentence: `3036` "structure of 54 bytes", `3010` "algorithm
  header", `06 07 2a8648ce3d0201` "id-ecPublicKey", `06 05 2b8104000a`
  "secp256k1", `0322 00` "here come 34 bits… I mean 34 bytes of point". Binary
  formats lose their mystique fast once you read one.
- **`signMessage` / `verifySignature`** — after all that packaging, one line
  each: SHA-256 the message, ECDSA it. Note two deliberate choices:
  `verifySignature` returns `false` instead of throwing on malformed input,
  because garbage from a peer is *routine*, not exceptional; and verification
  needs only `(address, message, signature)` — all public — which is the entire
  point of the lecture.

## What this buys the blockchain

With signatures, "ownership" gets a technical meaning, needing no registry, no
government, no customer database:

> A coin is *owned by an address*. Spending it requires a signature that
> verifies against that address. The network doesn't know who you are —
> it knows **what you can prove**.

The brutal flip side: the key *is* the identity. Lose `d` (delete
`wallets/wallet-3001.key`) and the coins are frozen forever — provably owned,
permanently unspendable, no recovery desk. Leak `d` and the thief *is* you, as
far as mathematics is concerned. Self-custody is self-responsibility; that
trade-off is the product.

## Exercises

1. Ten-line script: import `crypto.ts`, generate a key, sign the hex message
   `"deadbeef"`, verify it. Then flip one hex digit of the message and verify
   again. Then verify the original message against a *different* fresh public
   key. Predict both failures before you run it.
2. Our address *is* the public key. Bitcoin's is `HASH(public key)`, and the
   key itself is only revealed at spend time. This shields unspent coins
   against a future adversary that can invert `Q → d`. What adversary is that?
   (Two words, rhymes with "wantum".) What does this imply about *reusing* a
   Bitcoin address after spending from it once?
3. Print `SPKI_PREFIX_COMPRESSED.length` and an address's byte length; check
   they sum to 56 and match the `3036` (= 54 content bytes + 2 header) claim
   above. Byte-counting an ASN.1 header once in your life builds permanent
   immunity to fear of binary formats.
4. Thought experiment: why does `verifySignature` take the *address* as the
   verification key, rather than looking up "the sender" anywhere? What
   database would a naive designer reach for here, and why does its absence
   make the system permissionless?
