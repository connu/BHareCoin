import type { LedgerState } from './ledger.ts';
import { validateStandaloneTransaction } from './ledger.ts';
import type { Transaction } from './transaction.ts';

// The waiting room: valid transactions that have been broadcast but not yet
// included in a block. Every node keeps its own pool.
export class TransactionPool {
  private transactions: Transaction[] = [];

  getTransactions(): readonly Transaction[] {
    return this.transactions;
  }

  addTransaction(transaction: Transaction, state: LedgerState): boolean {
    // Must be includable in the next block right now — any kind (transfer,
    // swap, liquidity, issue), validated against the current ledger state.
    if (!validateStandaloneTransaction(transaction, state)) {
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

  // After the chain changes, drop pool txs that are no longer valid against the
  // new state — inputs spent, or (for AMM txs) prices moved out of range.
  update(state: LedgerState): void {
    this.transactions = this.transactions.filter((transaction) =>
      validateStandaloneTransaction(transaction, state),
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
