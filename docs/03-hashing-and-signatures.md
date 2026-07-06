# Lecture 3 — Hashes and signatures (`crypto.rs`)

Open `src/crypto.rs`. It is 83 lines, and it is the foundation stone: every
other module ultimately rests on the two tools defined here. Master this
lecture and nothing later will feel mystical.

## 1. Hash functions: fingerprints for data

A **cryptographic hash function** takes any input — a byte, a novel, a
block of transactions — and produces a fixed-size output, here 256 bits
(printed as 64 hex characters). We use SHA-256, the same function Bitcoin
uses.

```rust
pub fn sha256_hex(data: &str) -> String {
    hex::encode(Sha256::digest(data.as_bytes()))
}
```

That's the entire implementation — the `sha2` library does the math. What
matters is the *contract* a cryptographic hash provides:

1. **Deterministic.** Same input → same output, always, on every machine.
2. **Avalanche.** Change one bit of input and the output is completely
   different — not slightly different, unrecognizably different.
3. **One-way.** Given an output, there is no way to find an input that
   produces it, except guessing.
4. **Collision-resistant.** Nobody can find *two different inputs* with the
   same output. (For SHA-256 you'd need ~2¹²⁸ attempts. The sun will die
   first.)

Try it yourself:

```sh
echo -n "hello" | shasum -a 256
# 2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824
echo -n "hellp" | shasum -a 256
# 5c39...completely different
```

A hash is therefore a **commitment**. If I publish the hash of some data,
I've committed to that exact data: later I can reveal it and anyone can
check the fingerprint matches, and I could not have prepared a *different*
data set with the same fingerprint. This project uses hashes as commitments
in three places, and it's worth previewing them now:

- **A block's hash** commits to everything in the block — including the
  previous block's hash, which is what interlocks history (Lecture 4).
- **A transaction's id** is the hash of what it spends, where it pays, and
  its operation parameters (Lecture 7). Signatures sign *this id*.
- **The Proof-of-Stake lottery ticket** is a hash, because a hash is
  deterministic yet unpredictable — perfect for a fair lottery (Lecture 5).

## 2. Key pairs: an identity you can prove

Now the second tool. **Public-key cryptography** gives every participant a
pair of mathematically linked numbers:

- a **private key** — a random 256-bit number you keep secret;
- a **public key** — derived from the private key by a one-way computation.

Deriving public from private is easy. Going backwards is (as far as anyone
knows) computationally impossible. So you can hand out your public key
freely — it *is* your identity — while only you hold the private key that
proves the identity is yours.

This project uses the **secp256k1** elliptic curve, the same one as Bitcoin
and Ethereum. You don't need the curve math; you need the interface:

```rust
/// A private key is just a random 256-bit number, stored as 64 hex chars.
pub fn generate_private_key() -> String {
    hex::encode(SigningKey::random(&mut OsRng).to_bytes())
}
```

Pause on how remarkable that is: **an identity is created by picking a
random number.** No registration, no authority, no account creation. Won't
two people pick the same number? There are 2²⁵⁶ possibilities — more than
the number of atoms in the observable universe, squared-ish. No.

`OsRng` is the operating system's cryptographically secure randomness — the
one place where "random" must mean *really* random, since a guessable
private key is stolen money.

### Addresses

```rust
pub fn public_key_from_private(private_key_hex: &str) -> Option<String> {
    // ... the compressed public key: 33 bytes / 66 hex chars,
    // starting with 02 or 03
}
```

In this chain, your **address** — where people send you money — is simply
your public key, hex-encoded. ("Compressed" is a curve detail: a point on
the curve is (x, y), but y is derivable from x up to a sign, so we store x
plus one prefix byte, `02` or `03`, saying which half. Hence
`is_valid_address` checks: 66 lowercase hex chars starting `02`/`03`.)

Real chains usually hash the public key again to form the address; this
project skips that step for transparency — what you see is the key itself.

## 3. Digital signatures: unforgeable consent

Here is the tool that solves Lecture 1's Problem 1 (forgery). A **digital
signature** scheme (we use ECDSA — Elliptic Curve Digital Signature
Algorithm) provides two operations:

```rust
sign(private_key, message)            -> signature
verify(public_key, message, signature) -> true / false
```

with the property: only the holder of the private key can produce a
signature that verifies against the matching public key **for that
message**. Change the message even slightly and the signature is invalid.
So a signature is *unforgeable, message-specific consent*: "the owner of
this address approved exactly this content."

The implementation:

```rust
pub fn sign_message(private_key_hex: &str, message_hex: &str) -> String {
    let key = signing_key(private_key_hex).expect("signer holds a valid private key");
    let message = hex::decode(message_hex).expect("message is hex");
    let signature: Signature = key.sign(&message);
    hex::encode(signature.to_der().as_bytes())
}
```

(DER is just a standard byte-encoding for signatures. And per convention,
what's signed is the SHA-256 hash of the content, not the raw content —
which is why the parameter is `message_hex`: it's a hash, like a
transaction id.)

Now look carefully at `verify_signature`, because it teaches this
codebase's security posture:

```rust
/// A malformed key or signature from a peer is invalid, not exceptional.
pub fn verify_signature(public_key_hex: &str, message_hex: &str, signature_hex: &str) -> bool {
    let (Ok(public_key), Ok(message), Ok(signature)) = (
        hex::decode(public_key_hex),
        hex::decode(message_hex),
        hex::decode(signature_hex),
    ) else {
        return false;
    };
    let Ok(key) = VerifyingKey::from_sec1_bytes(&public_key) else { return false; };
    let Ok(signature) = Signature::from_der(&signature) else { return false; };
    key.verify(&message, &signature).is_ok()
}
```

Every parse step can fail, and every failure returns `false` — never a
crash. Why the asymmetry with `sign_message`, which happily panics on a bad
key? Because of **who supplies the input**. You own your signing key; if
it's malformed, *your node* has a bug and crashing loudly is correct. But
verification runs on data from **strangers on the network**. A peer sending
garbage must cost us nothing: their data is simply *invalid*. Hostile input
is a normal input class, handled by returning `false`. You'll see this
philosophy again in `storage.rs` (a corrupt file → start fresh) and `p2p.rs`
(unparseable message → ignore).

## 4. The test tells the story

```rust
#[test]
fn roundtrip_sign_verify() {
    let private = generate_private_key();
    let address = public_key_from_private(&private).unwrap();
    assert!(is_valid_address(&address));
    let message = sha256_hex("hello");
    let signature = sign_message(&private, &message);
    assert!(verify_signature(&address, &message, &signature));
    assert!(!verify_signature(&address, &sha256_hex("tampered"), &signature));
}
```

Generate an identity, sign a message, verify it — and confirm the signature
does **not** verify for different content. That last assertion is the whole
point of signatures.

## 5. Where this leaves us

Two primitives, two guarantees:

| Primitive | Guarantee | Used for |
|-----------|-----------|----------|
| SHA-256 hash | This exact data, unmodified | Block linkage, transaction ids, lottery tickets |
| ECDSA signature | The key-holder approved this exact data | Authorizing every spend |

Everything else in the system is careful bookkeeping built on these two.
Notice also what we *didn't* need: no encryption. A blockchain is public;
nothing is secret except private keys. The magic is integrity and
authenticity, not confidentiality.

→ [Lecture 4: Blocks and the chain](04-blocks-and-the-chain.md)
