//! SHA-256 hashing plus secp256k1 keys and ECDSA signatures.
//!
//! Same primitives (and the same on-the-wire formats) as the TypeScript
//! original: 64-hex private scalars, compressed public keys as addresses,
//! DER-encoded ECDSA signatures over the SHA-256 of the message.

use k256::ecdsa::signature::{Signer, Verifier};
use k256::ecdsa::{Signature, SigningKey, VerifyingKey};
use rand_core::OsRng;
use sha2::{Digest, Sha256};

pub fn sha256_hex(data: &str) -> String {
    hex::encode(Sha256::digest(data.as_bytes()))
}

/// A private key is just a random 256-bit number, stored as 64 hex chars.
pub fn generate_private_key() -> String {
    hex::encode(SigningKey::random(&mut OsRng).to_bytes())
}

fn signing_key(private_key_hex: &str) -> Option<SigningKey> {
    let bytes = hex::decode(private_key_hex).ok()?;
    SigningKey::from_slice(&bytes).ok()
}

/// An address is the compressed secp256k1 public key: 33 bytes / 66 hex chars,
/// starting with 02 or 03 (which half of the curve the y coordinate is on).
pub fn public_key_from_private(private_key_hex: &str) -> Option<String> {
    let key = signing_key(private_key_hex)?;
    Some(hex::encode(
        key.verifying_key().to_encoded_point(true).as_bytes(),
    ))
}

pub fn is_valid_address(address: &str) -> bool {
    address.len() == 66
        && (address.starts_with("02") || address.starts_with("03"))
        && address.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

/// ECDSA over the SHA-256 of the message bytes. Returns a DER signature as hex.
/// Panics only if the private key is invalid — callers own their own keys.
pub fn sign_message(private_key_hex: &str, message_hex: &str) -> String {
    let key = signing_key(private_key_hex).expect("signer holds a valid private key");
    let message = hex::decode(message_hex).expect("message is hex");
    let signature: Signature = key.sign(&message);
    hex::encode(signature.to_der().as_bytes())
}

/// A malformed key or signature from a peer is invalid, not exceptional.
pub fn verify_signature(public_key_hex: &str, message_hex: &str, signature_hex: &str) -> bool {
    let (Ok(public_key), Ok(message), Ok(signature)) = (
        hex::decode(public_key_hex),
        hex::decode(message_hex),
        hex::decode(signature_hex),
    ) else {
        return false;
    };
    let Ok(key) = VerifyingKey::from_sec1_bytes(&public_key) else {
        return false;
    };
    let Ok(signature) = Signature::from_der(&signature) else {
        return false;
    };
    key.verify(&message, &signature).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
