import { isValidAddress, sha256, verifySignature } from './crypto.ts';
import { getBlockReward } from './monetary.ts';

// The two assets in this economy. COIN is the native, staked, fee-paying money;
// TOKEN is a second asset that trades against COIN on the AMM (see amm.ts).
export const COIN = 'COIN';
export const TOKEN = 'TOKEN';
export const ASSET_IDS = [COIN, TOKEN] as const;

// A capped, fixed token supply — no authority needed, every node can check it.
export const TOKEN_MAX_SUPPLY = 1_000_000;

// Transaction kinds. 'transfer' is an ordinary payment; the rest are typed
// operations with their own validation and their own effect on ledger state —
// the same idea that separates a plain send from a contract call on real chains.
export type TxKind =
  | 'transfer'
  | 'issue'
  | 'swap'
  | 'addLiquidity'
  | 'removeLiquidity';

export type TxParams = Record<string, number | string>;

// A reference to a previous transaction output being spent, plus the
// signature proving the spender owns the address that output paid.
export class TxIn {
  readonly txOutId: string;
  readonly txOutIndex: number;
  readonly signature: string;

  constructor(txOutId: string, txOutIndex: number, signature: string) {
    this.txOutId = txOutId;
    this.txOutIndex = txOutIndex;
    this.signature = signature;
  }
}

export class TxOut {
  readonly address: string;
  readonly amount: number;
  readonly assetId: string;

  constructor(address: string, amount: number, assetId: string = COIN) {
    this.address = address;
    this.amount = amount;
    this.assetId = assetId;
  }
}

export class Transaction {
  readonly id: string;
  readonly txIns: TxIn[];
  readonly txOuts: TxOut[];
  readonly kind: TxKind;
  readonly params: TxParams;

  constructor(
    id: string,
    txIns: TxIn[],
    txOuts: TxOut[],
    kind: TxKind = 'transfer',
    params: TxParams = {},
  ) {
    this.id = id;
    this.txIns = txIns;
    this.txOuts = txOuts;
    this.kind = kind;
    this.params = params;
  }
}

// The ledger state: every output that has been created and not yet spent.
export class UnspentTxOut {
  readonly txOutId: string;
  readonly txOutIndex: number;
  readonly address: string;
  readonly amount: number;
  readonly assetId: string;

  constructor(
    txOutId: string,
    txOutIndex: number,
    address: string,
    amount: number,
    assetId: string = COIN,
  ) {
    this.txOutId = txOutId;
    this.txOutIndex = txOutIndex;
    this.address = address;
    this.amount = amount;
    this.assetId = assetId;
  }
}

// The transaction id commits to WHAT is spent, WHERE it goes, WHICH assets, and
// (for typed txs) the operation and its parameters — but never the signatures
// (they sign this id, so they can't be part of it: chicken-and-egg).
export const getTransactionId = (transaction: Transaction): string => {
  const txInContent = transaction.txIns
    .map((txIn) => `${txIn.txOutId}${txIn.txOutIndex}`)
    .join('');
  const txOutContent = transaction.txOuts
    .map((txOut) => `${txOut.address}${txOut.amount}${txOut.assetId}`)
    .join('');
  const paramsContent = `${transaction.kind}${JSON.stringify(transaction.params)}`;
  return sha256(txInContent + txOutContent + paramsContent);
};

export const findUnspentTxOut = (
  txOutId: string,
  txOutIndex: number,
  unspentTxOuts: readonly UnspentTxOut[],
): UnspentTxOut | undefined =>
  unspentTxOuts.find(
    (uTxO) => uTxO.txOutId === txOutId && uTxO.txOutIndex === txOutIndex,
  );

// Balance of one asset (COIN by default) held by an address.
export const getBalance = (
  address: string,
  unspentTxOuts: readonly UnspentTxOut[],
  assetId: string = COIN,
): number =>
  unspentTxOuts
    .filter((uTxO) => uTxO.address === address && uTxO.assetId === assetId)
    .reduce((sum, uTxO) => sum + uTxO.amount, 0);

// The coinbase transaction creates new COIN as the minting reward. It has a
// fake input (indexed by block height so each block's coinbase id is unique).
// The minter also collects the total fees from every other tx in the block.
export const getCoinbaseTransaction = (
  minterAddress: string,
  blockIndex: number,
  totalFees: number,
): Transaction => {
  const txIn = new TxIn('', blockIndex, '');
  const txOuts = [new TxOut(minterAddress, getBlockReward(blockIndex) + totalFees, COIN)];
  const id = getTransactionId(new Transaction('', [txIn], txOuts));
  return new Transaction(id, [txIn], txOuts);
};

export const isCoinbase = (transaction: Transaction): boolean =>
  transaction.txIns.length === 1 && transaction.txIns[0]?.txOutId === '';

// Sum inputs / outputs of one asset. Used for per-asset conservation.
export const sumInputs = (
  transaction: Transaction,
  unspentTxOuts: readonly UnspentTxOut[],
  assetId: string,
): number =>
  transaction.txIns.reduce((sum, txIn) => {
    const ref = findUnspentTxOut(txIn.txOutId, txIn.txOutIndex, unspentTxOuts);
    return sum + (ref !== undefined && ref.assetId === assetId ? ref.amount : 0);
  }, 0);

export const sumOutputs = (
  transaction: Transaction,
  assetId: string,
): number =>
  transaction.txOuts
    .filter((txOut) => txOut.assetId === assetId)
    .reduce((sum, txOut) => sum + txOut.amount, 0);

// Only ordinary transfers pay a fee (COIN in − COIN out). Typed AMM txs move
// value into/out of the pool, which is not a fee, so they contribute nothing.
export const getTransactionFee = (
  transaction: Transaction,
  unspentTxOuts: readonly UnspentTxOut[],
): number => {
  if (transaction.kind !== 'transfer') return 0;
  return sumInputs(transaction, unspentTxOuts, COIN) - sumOutputs(transaction, COIN);
};

// The address that authorises a transaction: the owner of its inputs. Every
// input must reference an output paid to the SAME address, and each signature
// must verify against that address over the transaction id.
export const getAuthorisedSender = (
  transaction: Transaction,
  unspentTxOuts: readonly UnspentTxOut[],
): string | null => {
  if (transaction.txIns.length === 0) return null;
  let sender: string | null = null;
  for (const txIn of transaction.txIns) {
    const ref = findUnspentTxOut(txIn.txOutId, txIn.txOutIndex, unspentTxOuts);
    if (ref === undefined) return null;
    if (sender === null) sender = ref.address;
    else if (ref.address !== sender) return null;
    if (!verifySignature(ref.address, transaction.id, txIn.signature)) return null;
  }
  return sender;
};

export const isValidTransactionStructure = (
  transaction: Transaction,
): boolean =>
  typeof transaction.id === 'string' &&
  typeof transaction.kind === 'string' &&
  typeof transaction.params === 'object' &&
  transaction.params !== null &&
  Array.isArray(transaction.txIns) &&
  transaction.txIns.every(
    (txIn) =>
      typeof txIn.txOutId === 'string' &&
      typeof txIn.txOutIndex === 'number' &&
      typeof txIn.signature === 'string',
  ) &&
  Array.isArray(transaction.txOuts) &&
  transaction.txOuts.every(
    (txOut) =>
      typeof txOut.address === 'string' &&
      typeof txOut.amount === 'number' &&
      typeof txOut.assetId === 'string',
  );

// Validate an ordinary transfer: signatures authorise it, outputs are well
// formed, and value is conserved PER ASSET — no asset may be created, and only
// COIN may be left behind as a fee (tokens must balance exactly).
export const validateTransaction = (
  transaction: Transaction,
  unspentTxOuts: readonly UnspentTxOut[],
): boolean => {
  if (transaction.kind !== 'transfer') {
    console.log(`validateTransaction called on non-transfer kind: ${transaction.kind}`);
    return false;
  }
  if (getTransactionId(transaction) !== transaction.id) {
    console.log(`invalid tx id: ${transaction.id}`);
    return false;
  }
  if (transaction.txIns.length === 0 || transaction.txOuts.length === 0) {
    console.log('transaction must have at least one input and output');
    return false;
  }
  if (getAuthorisedSender(transaction, unspentTxOuts) === null) {
    console.log('transaction inputs are unauthorised, mixed-owner, or spent');
    return false;
  }
  for (const txOut of transaction.txOuts) {
    if (!isValidAddress(txOut.address)) {
      console.log(`invalid address in txOut: ${txOut.address}`);
      return false;
    }
    if (!ASSET_IDS.includes(txOut.assetId as (typeof ASSET_IDS)[number])) {
      console.log(`unknown asset in txOut: ${txOut.assetId}`);
      return false;
    }
    if (!Number.isInteger(txOut.amount) || txOut.amount <= 0) {
      console.log(`invalid amount in txOut: ${txOut.amount}`);
      return false;
    }
  }
  for (const assetId of ASSET_IDS) {
    const totalIn = sumInputs(transaction, unspentTxOuts, assetId);
    const totalOut = sumOutputs(transaction, assetId);
    if (totalOut > totalIn) {
      console.log(`tx creates ${assetId}: in=${totalIn} out=${totalOut}`);
      return false;
    }
    // Non-COIN assets must balance exactly — you cannot "tip" the minter in TOKEN.
    if (assetId !== COIN && totalOut !== totalIn) {
      console.log(`tx burns ${assetId}: in=${totalIn} out=${totalOut}`);
      return false;
    }
  }
  return true;
};

// Validate the block's coinbase: exactly one COIN output paying reward + fees.
export const validateCoinbaseTransaction = (
  transaction: Transaction | undefined,
  blockIndex: number,
  totalFees: number,
): boolean => {
  if (transaction === undefined) {
    console.log('block is missing its coinbase transaction');
    return false;
  }
  if (getTransactionId(transaction) !== transaction.id) {
    console.log('invalid coinbase tx id');
    return false;
  }
  const txIn = transaction.txIns[0];
  if (transaction.txIns.length !== 1 || txIn === undefined) {
    console.log('coinbase must have exactly one txIn');
    return false;
  }
  if (txIn.txOutIndex !== blockIndex) {
    console.log('coinbase txIn index must equal block height');
    return false;
  }
  const txOut = transaction.txOuts[0];
  if (transaction.txOuts.length !== 1 || txOut === undefined) {
    console.log('coinbase must have exactly one txOut');
    return false;
  }
  if (txOut.assetId !== COIN) {
    console.log('coinbase must pay COIN');
    return false;
  }
  const expected = getBlockReward(blockIndex) + totalFees;
  if (txOut.amount !== expected) {
    console.log(`coinbase must pay exactly reward+fees (${expected}), got ${txOut.amount}`);
    return false;
  }
  return true;
};

export const hasDuplicateTxIns = (
  transactions: readonly Transaction[],
): boolean => {
  const seen = new Set<string>();
  for (const transaction of transactions) {
    for (const txIn of transaction.txIns) {
      if (txIn.txOutId === '') continue; // coinbase fake input
      const key = `${txIn.txOutId}:${txIn.txOutIndex}`;
      if (seen.has(key)) {
        console.log(`duplicate txIn in block: ${key}`);
        return true;
      }
      seen.add(key);
    }
  }
  return false;
};
