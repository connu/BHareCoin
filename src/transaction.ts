import { isValidAddress, sha256, verifySignature } from './crypto.ts';

export const COINBASE_AMOUNT = 50;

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

  constructor(address: string, amount: number) {
    this.address = address;
    this.amount = amount;
  }
}

export class Transaction {
  readonly id: string;
  readonly txIns: TxIn[];
  readonly txOuts: TxOut[];

  constructor(id: string, txIns: TxIn[], txOuts: TxOut[]) {
    this.id = id;
    this.txIns = txIns;
    this.txOuts = txOuts;
  }
}

// The ledger state: every output that has been created and not yet spent.
export class UnspentTxOut {
  readonly txOutId: string;
  readonly txOutIndex: number;
  readonly address: string;
  readonly amount: number;

  constructor(
    txOutId: string,
    txOutIndex: number,
    address: string,
    amount: number,
  ) {
    this.txOutId = txOutId;
    this.txOutIndex = txOutIndex;
    this.address = address;
    this.amount = amount;
  }
}

// The transaction id commits to WHAT is spent and WHERE it goes — but not the
// signatures (they sign this id, so they can't be part of it: chicken-and-egg).
export const getTransactionId = (transaction: Transaction): string => {
  const txInContent = transaction.txIns
    .map((txIn) => `${txIn.txOutId}${txIn.txOutIndex}`)
    .join('');
  const txOutContent = transaction.txOuts
    .map((txOut) => `${txOut.address}${txOut.amount}`)
    .join('');
  return sha256(txInContent + txOutContent);
};

export const findUnspentTxOut = (
  txOutId: string,
  txOutIndex: number,
  unspentTxOuts: readonly UnspentTxOut[],
): UnspentTxOut | undefined =>
  unspentTxOuts.find(
    (uTxO) => uTxO.txOutId === txOutId && uTxO.txOutIndex === txOutIndex,
  );

export const getBalance = (
  address: string,
  unspentTxOuts: readonly UnspentTxOut[],
): number =>
  unspentTxOuts
    .filter((uTxO) => uTxO.address === address)
    .reduce((sum, uTxO) => sum + uTxO.amount, 0);

// The coinbase transaction creates new coins as the minting reward. It has a
// fake input (indexed by block height so each block's coinbase id is unique).
export const getCoinbaseTransaction = (
  minterAddress: string,
  blockIndex: number,
): Transaction => {
  const txIn = new TxIn('', blockIndex, '');
  const txOuts = [new TxOut(minterAddress, COINBASE_AMOUNT)];
  const id = getTransactionId(new Transaction('', [txIn], txOuts));
  return new Transaction(id, [txIn], txOuts);
};

export const isValidTransactionStructure = (
  transaction: Transaction,
): boolean =>
  typeof transaction.id === 'string' &&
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
      typeof txOut.address === 'string' && typeof txOut.amount === 'number',
  );

export const validateTransaction = (
  transaction: Transaction,
  unspentTxOuts: readonly UnspentTxOut[],
): boolean => {
  if (getTransactionId(transaction) !== transaction.id) {
    console.log(`invalid tx id: ${transaction.id}`);
    return false;
  }
  if (transaction.txIns.length === 0 || transaction.txOuts.length === 0) {
    console.log('transaction must have at least one input and output');
    return false;
  }
  for (const txOut of transaction.txOuts) {
    if (!isValidAddress(txOut.address)) {
      console.log(`invalid address in txOut: ${txOut.address}`);
      return false;
    }
    if (!Number.isInteger(txOut.amount) || txOut.amount <= 0) {
      console.log(`invalid amount in txOut: ${txOut.amount}`);
      return false;
    }
  }
  let totalIn = 0;
  for (const txIn of transaction.txIns) {
    const referenced = findUnspentTxOut(
      txIn.txOutId,
      txIn.txOutIndex,
      unspentTxOuts,
    );
    if (referenced === undefined) {
      console.log(`txIn refers to a missing/spent output: ${txIn.txOutId}`);
      return false;
    }
    // The signature must verify against the ADDRESS THE COINS WERE SENT TO —
    // that is what makes coins spendable only by their owner.
    if (!verifySignature(referenced.address, transaction.id, txIn.signature)) {
      console.log(`invalid signature on txIn for output ${txIn.txOutId}`);
      return false;
    }
    totalIn += referenced.amount;
  }
  const totalOut = transaction.txOuts.reduce(
    (sum, txOut) => sum + txOut.amount,
    0,
  );
  if (totalIn !== totalOut) {
    // No coins created or destroyed by a normal transaction — only coinbase mints.
    console.log(`tx in/out mismatch: in=${totalIn} out=${totalOut}`);
    return false;
  }
  return true;
};

const validateCoinbaseTransaction = (
  transaction: Transaction | undefined,
  blockIndex: number,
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
  if (txOut.amount !== COINBASE_AMOUNT) {
    console.log(`coinbase reward must be exactly ${COINBASE_AMOUNT}`);
    return false;
  }
  return true;
};

const hasDuplicateTxIns = (transactions: readonly Transaction[]): boolean => {
  const seen = new Set<string>();
  for (const transaction of transactions) {
    for (const txIn of transaction.txIns) {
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

const validateBlockTransactions = (
  transactions: readonly Transaction[],
  unspentTxOuts: readonly UnspentTxOut[],
  blockIndex: number,
): boolean => {
  if (!validateCoinbaseTransaction(transactions[0], blockIndex)) {
    return false;
  }
  if (hasDuplicateTxIns(transactions)) {
    return false;
  }
  return transactions
    .slice(1)
    .every((transaction) => validateTransaction(transaction, unspentTxOuts));
};

// Validate a block's transactions and, if valid, return the ledger state
// after applying them: consumed outputs removed, new outputs added.
export const processTransactions = (
  transactions: readonly Transaction[],
  unspentTxOuts: readonly UnspentTxOut[],
  blockIndex: number,
): UnspentTxOut[] | null => {
  if (!validateBlockTransactions(transactions, unspentTxOuts, blockIndex)) {
    return null;
  }
  const newOutputs = transactions.flatMap((transaction) =>
    transaction.txOuts.map(
      (txOut, index) =>
        new UnspentTxOut(transaction.id, index, txOut.address, txOut.amount),
    ),
  );
  const consumed = new Set(
    transactions.flatMap((transaction) =>
      transaction.txIns.map((txIn) => `${txIn.txOutId}:${txIn.txOutIndex}`),
    ),
  );
  return unspentTxOuts
    .filter((uTxO) => !consumed.has(`${uTxO.txOutId}:${uTxO.txOutIndex}`))
    .concat(newOutputs);
};
