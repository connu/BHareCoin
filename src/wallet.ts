import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname } from 'node:path';
import {
  generatePrivateKey,
  getPublicKeyFromPrivate,
  isValidAddress,
  signMessage,
} from './crypto.ts';
import type { TransactionPool } from './transactionPool.ts';
import {
  getBalance,
  getTransactionId,
  Transaction,
  TxIn,
  TxOut,
} from './transaction.ts';
import type { UnspentTxOut } from './transaction.ts';

export class Wallet {
  private readonly privateKey: string;

  // Loads the private key from disk, or generates and saves a new one.
  constructor(keyFile: string) {
    if (existsSync(keyFile)) {
      const key = readFileSync(keyFile, 'utf8').trim();
      if (!/^[0-9a-f]{64}$/.test(key)) {
        throw new Error(`wallet file ${keyFile} does not contain a valid key`);
      }
      this.privateKey = key;
    } else {
      this.privateKey = generatePrivateKey();
      mkdirSync(dirname(keyFile), { recursive: true });
      writeFileSync(keyFile, `${this.privateKey}\n`);
      console.log(`new wallet created at ${keyFile}`);
    }
  }

  getAddress(): string {
    return getPublicKeyFromPrivate(this.privateKey);
  }

  getBalance(unspentTxOuts: readonly UnspentTxOut[]): number {
    return getBalance(this.getAddress(), unspentTxOuts);
  }

  // Build and sign a transaction: gather enough of our own unspent outputs to
  // cover the amount, pay the receiver, and send any leftover back to
  // ourselves as change (outputs must be spent whole — like banknotes).
  createTransaction(
    receiverAddress: string,
    amount: number,
    unspentTxOuts: readonly UnspentTxOut[],
    pool: TransactionPool,
  ): Transaction | null {
    if (!isValidAddress(receiverAddress)) {
      console.log(`cannot send: invalid receiver address ${receiverAddress}`);
      return null;
    }
    if (!Number.isInteger(amount) || amount <= 0) {
      console.log(`cannot send: invalid amount ${amount}`);
      return null;
    }
    const myAddress = this.getAddress();
    // Skip outputs we've already promised to spend in a pending pool tx.
    const spentInPool = new Set(
      pool
        .getTransactions()
        .flatMap((transaction) => transaction.txIns)
        .map((txIn) => `${txIn.txOutId}:${txIn.txOutIndex}`),
    );
    const spendable = unspentTxOuts.filter(
      (uTxO) =>
        uTxO.address === myAddress &&
        !spentInPool.has(`${uTxO.txOutId}:${uTxO.txOutIndex}`),
    );

    const included: UnspentTxOut[] = [];
    let gathered = 0;
    for (const uTxO of spendable) {
      included.push(uTxO);
      gathered += uTxO.amount;
      if (gathered >= amount) break;
    }
    if (gathered < amount) {
      console.log(`cannot send: balance ${gathered} < amount ${amount}`);
      return null;
    }

    const txOuts = [new TxOut(receiverAddress, amount)];
    if (gathered > amount) {
      txOuts.push(new TxOut(myAddress, gathered - amount));
    }
    const unsignedTxIns = included.map(
      (uTxO) => new TxIn(uTxO.txOutId, uTxO.txOutIndex, ''),
    );
    const id = getTransactionId(new Transaction('', unsignedTxIns, txOuts));
    const signedTxIns = unsignedTxIns.map(
      (txIn) =>
        new TxIn(txIn.txOutId, txIn.txOutIndex, signMessage(this.privateKey, id)),
    );
    return new Transaction(id, signedTxIns, txOuts);
  }
}
