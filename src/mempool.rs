//! The waiting room: valid transactions that have been broadcast but not yet
//! included in a block. Every node keeps its own pool.

use std::collections::HashSet;

use crate::ledger::{validate_standalone_transaction, LedgerState};
use crate::transaction::{Transaction, TxError};

#[derive(Default)]
pub struct Mempool {
    transactions: Vec<Transaction>,
}

impl Mempool {
    pub fn transactions(&self) -> &[Transaction] {
        &self.transactions
    }

    /// Must be includable in the next block right now — any kind (transfer,
    /// swap, liquidity, issue, order), validated against the current ledger
    /// state. Returns Ok(false) for a duplicate (normal during gossip).
    pub fn add_transaction(
        &mut self,
        tx: Transaction,
        state: &LedgerState,
    ) -> Result<bool, TxError> {
        validate_standalone_transaction(&tx, state)?;
        if self.transactions.iter().any(|pooled| pooled.id == tx.id) {
            return Ok(false);
        }
        if self.conflicts_with_pool(&tx) {
            return Err(TxError::DuplicateTxIn(
                "double-spends an output already spent in the pool".into(),
            ));
        }
        self.transactions.push(tx);
        Ok(true)
    }

    /// After the chain changes, drop pool txs that are no longer valid against
    /// the new state — inputs spent, or (for AMM/book txs) prices moved out of
    /// range.
    pub fn update(&mut self, state: &LedgerState) {
        self.transactions
            .retain(|tx| validate_standalone_transaction(tx, state).is_ok());
    }

    fn conflicts_with_pool(&self, tx: &Transaction) -> bool {
        let pooled: HashSet<(&str, u64)> = self
            .transactions
            .iter()
            .flat_map(|pooled| pooled.tx_ins.iter())
            .map(|tx_in| (tx_in.tx_out_id.as_str(), tx_in.tx_out_index))
            .collect();
        tx.tx_ins
            .iter()
            .any(|tx_in| pooled.contains(&(tx_in.tx_out_id.as_str(), tx_in.tx_out_index)))
    }
}
