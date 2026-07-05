import {
  createECDH,
  createHash,
  createPrivateKey,
  createPublicKey,
  sign as cryptoSign,
  verify as cryptoVerify,
} from 'node:crypto';
import type { KeyObject } from 'node:crypto';

export const sha256 = (data: string): string =>
  createHash('sha256').update(data).digest('hex');

// A private key is just a random 256-bit number, stored as 64 hex chars.
export const generatePrivateKey = (): string => {
  const ecdh = createECDH('secp256k1');
  ecdh.generateKeys();
  return ecdh.getPrivateKey('hex').padStart(64, '0');
};

// An address is the compressed secp256k1 public key: 33 bytes / 66 hex chars,
// starting with 02 or 03 (which half of the curve the y coordinate is on).
export const getPublicKeyFromPrivate = (privateKeyHex: string): string => {
  const ecdh = createECDH('secp256k1');
  ecdh.setPrivateKey(Buffer.from(privateKeyHex, 'hex'));
  return ecdh.getPublicKey('hex', 'compressed');
};

export const isValidAddress = (address: string): boolean =>
  /^0[23][0-9a-f]{64}$/.test(address);

// node:crypto signs with KeyObjects, so we bridge from our raw hex keys.
// Private: build a JWK (d = private scalar, x/y = public point coordinates).
const toPrivateKeyObject = (privateKeyHex: string): KeyObject => {
  const ecdh = createECDH('secp256k1');
  ecdh.setPrivateKey(Buffer.from(privateKeyHex, 'hex'));
  const uncompressedPoint = ecdh.getPublicKey(); // 65 bytes: 04 || x || y
  return createPrivateKey({
    key: {
      kty: 'EC',
      crv: 'secp256k1',
      d: Buffer.from(privateKeyHex, 'hex').toString('base64url'),
      x: uncompressedPoint.subarray(1, 33).toString('base64url'),
      y: uncompressedPoint.subarray(33, 65).toString('base64url'),
    },
    format: 'jwk',
  });
};

// Public: wrap the compressed point in a DER/SPKI envelope. The prefix is the
// fixed ASN.1 header meaning "EC public key on curve secp256k1, 33-byte point".
const SPKI_PREFIX_COMPRESSED = Buffer.from(
  '3036301006072a8648ce3d020106052b8104000a032200',
  'hex',
);

const toPublicKeyObject = (compressedPublicKeyHex: string): KeyObject =>
  createPublicKey({
    key: Buffer.concat([
      SPKI_PREFIX_COMPRESSED,
      Buffer.from(compressedPublicKeyHex, 'hex'),
    ]),
    format: 'der',
    type: 'spki',
  });

// ECDSA over the SHA-256 of the message. Returns a DER signature as hex.
export const signMessage = (
  privateKeyHex: string,
  messageHex: string,
): string =>
  cryptoSign(
    'sha256',
    Buffer.from(messageHex, 'hex'),
    toPrivateKeyObject(privateKeyHex),
  ).toString('hex');

export const verifySignature = (
  publicKeyHex: string,
  messageHex: string,
  signatureHex: string,
): boolean => {
  try {
    return cryptoVerify(
      'sha256',
      Buffer.from(messageHex, 'hex'),
      toPublicKeyObject(publicKeyHex),
      Buffer.from(signatureHex, 'hex'),
    );
  } catch {
    // malformed key or signature from a peer — invalid, not exceptional
    return false;
  }
};
