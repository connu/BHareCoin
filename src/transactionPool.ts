import type { Transaction, UnspentTxOut } from './transaction.ts';
import {
  findUnspentTxOut,
  isValidTransactionStructure,
  validateTransaction,
} from './transaction.ts';

// The waiting room: valid transactions that have been broadcast but not yet
// included in a block. Every node keeps its own pool.
export class TransactionPool {
  private transactions: Transaction[] = [];

  getTransactions(): readonly Transaction[] {
    return this.transactions;
  }

  addTransaction(
    transaction: Transaction,
    unspentTxOuts: readonly UnspentTxOut[],
  ): boolean {
    if (!isValidTransactionStructure(transaction)) {
      console.log('rejecting pool tx: malformed structure');
      return false;
    }
    if (!validateTransaction(transaction, unspentTxOuts)) {
      console.log('rejecting pool tx: failed validation');
      return false;
    }
    if (this.transactions.some((pooled) => pooled.id === transaction.id)) {
      return false; // already have it (normal during gossip)
    }
    if (this.conflictsWithPool(transaction)) {
      console.log('rejecting pool tx: double-spends an output already in pool');
      return false;
    }
    this.transactions.push(transaction);
    return true;
  }

  // After the chain changes, drop pool txs whose inputs were spent by a block.
  update(unspentTxOuts: readonly UnspentTxOut[]): void {
    this.transactions = this.transactions.filter((transaction) =>
      transaction.txIns.every(
        (txIn) =>
          findUnspentTxOut(txIn.txOutId, txIn.txOutIndex, unspentTxOuts) !==
          undefined,
      ),
    );
  }

  private conflictsWithPool(transaction: Transaction): boolean {
    const pooledTxIns = new Set(
      this.transactions.flatMap((pooled) =>
        pooled.txIns.map((txIn) => `${txIn.txOutId}:${txIn.txOutIndex}`),
      ),
    );
    return transaction.txIns.some((txIn) =>
      pooledTxIns.has(`${txIn.txOutId}:${txIn.txOutIndex}`),
    );
  }
}
