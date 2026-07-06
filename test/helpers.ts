// Shared test helpers: build and sign transactions without a wallet file.
import {
  generatePrivateKey,
  getPublicKeyFromPrivate,
  signMessage,
} from '../src/crypto.ts';
import {
  getTransactionId,
  Transaction,
  TxIn,
  TxOut,
  UnspentTxOut,
} from '../src/transaction.ts';
import type { TxKind, TxParams } from '../src/transaction.ts';

export interface Identity {
  priv: string;
  address: string;
}

export const makeIdentity = (): Identity => {
  const priv = generatePrivateKey();
  return { priv, address: getPublicKeyFromPrivate(priv) };
};

export const utxo = (
  txOutId: string,
  index: number,
  address: string,
  amount: number,
  assetId = 'COIN',
): UnspentTxOut => new UnspentTxOut(txOutId, index, address, amount, assetId);

// Assemble a transaction, compute its id, and sign every input with `priv`.
export const buildTx = (
  priv: string,
  inputs: Array<{ txOutId: string; txOutIndex: number }>,
  txOuts: TxOut[],
  kind: TxKind = 'transfer',
  params: TxParams = {},
): Transaction => {
  const unsigned = inputs.map((i) => new TxIn(i.txOutId, i.txOutIndex, ''));
  const id = getTransactionId(new Transaction('', unsigned, txOuts, kind, params));
  const signed = unsigned.map((i) => new TxIn(i.txOutId, i.txOutIndex, signMessage(priv, id)));
  return new Transaction(id, signed, txOuts, kind, params);
};
