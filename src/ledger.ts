// The ledger: the complete protocol state and the single state-transition
// function that advances it. State is the UTXO set PLUS the AMM pool and its LP
// shares. Because a chain's state is a fold of this function over the block log,
// this is also exactly what rebuilds state when replaying a peer's chain or
// loading one from disk.

import type { AmmDelta, LpShares, Pool } from './amm.ts';
import {
  applyAddLiquidity,
  applyRemoveLiquidity,
  applySwap,
  emptyPool,
  validateAddLiquidity,
  validateRemoveLiquidity,
  validateSwap,
} from './amm.ts';
import { isValidAddress } from './crypto.ts';
import {
  COIN,
  getAuthorisedSender,
  getTransactionFee,
  getTransactionId,
  hasDuplicateTxIns,
  isValidTransactionStructure,
  sumInputs,
  sumOutputs,
  TOKEN,
  TOKEN_MAX_SUPPLY,
  UnspentTxOut,
  validateCoinbaseTransaction,
  validateTransaction,
} from './transaction.ts';
import type { Transaction } from './transaction.ts';

export interface LedgerState {
  unspentTxOuts: UnspentTxOut[];
  pool: Pool;
  lpShares: LpShares;
}

export const emptyLedger = (): LedgerState => ({
  unspentTxOuts: [],
  pool: emptyPool(),
  lpShares: new Map(),
});

const cloneLedger = (state: LedgerState): LedgerState => ({
  unspentTxOuts: [...state.unspentTxOuts],
  pool: { ...state.pool },
  lpShares: new Map(state.lpShares),
});

// Total TOKEN in existence = tokens sitting in wallets plus tokens locked in the
// pool. Used to enforce the fixed token cap on issuance.
export const getTokenSupply = (state: LedgerState): number =>
  state.unspentTxOuts
    .filter((u) => u.assetId === TOKEN)
    .reduce((sum, u) => sum + u.amount, 0) + state.pool.reserveToken;

// Issuance mints new TOKEN (up to a fixed cap), authenticated by a COIN input
// that is returned to the sender untouched. The synthetic-world money printer,
// but bounded and checkable by every node.
const validateIssue = (
  transaction: Transaction,
  state: LedgerState,
): boolean => {
  const sender = getAuthorisedSender(transaction, state.unspentTxOuts);
  if (sender === null) {
    console.log('issue: unauthorised inputs');
    return false;
  }
  for (const out of transaction.txOuts) {
    if (out.address !== sender || (out.assetId !== COIN && out.assetId !== TOKEN)) {
      console.log('issue: outputs must return to sender');
      return false;
    }
    if (!isValidAddress(out.address) || !Number.isInteger(out.amount) || out.amount <= 0) {
      return false;
    }
  }
  const coinIn = sumInputs(transaction, state.unspentTxOuts, COIN);
  if (coinIn <= 0 || coinIn !== sumOutputs(transaction, COIN)) {
    console.log('issue: needs a COIN input returned unspent as change');
    return false;
  }
  if (sumInputs(transaction, state.unspentTxOuts, TOKEN) !== 0) {
    console.log('issue: must not consume TOKEN');
    return false;
  }
  const minted = sumOutputs(transaction, TOKEN);
  if (minted <= 0) {
    console.log('issue: must mint a positive amount of TOKEN');
    return false;
  }
  if (getTokenSupply(state) + minted > TOKEN_MAX_SUPPLY) {
    console.log(`issue: exceeds token cap of ${TOKEN_MAX_SUPPLY}`);
    return false;
  }
  return true;
};

// Validate any single transaction against the current state, dispatching on its
// kind. The id/signature check here is what binds params to the signature —
// tampering with a swap's amountIn changes the id and breaks the signature.
export const validateStandaloneTransaction = (
  transaction: Transaction,
  state: LedgerState,
): boolean => {
  if (!isValidTransactionStructure(transaction)) {
    console.log('rejecting tx: malformed structure');
    return false;
  }
  if (getTransactionId(transaction) !== transaction.id) {
    console.log('rejecting tx: id does not match contents');
    return false;
  }
  switch (transaction.kind) {
    case 'transfer':
      return validateTransaction(transaction, state.unspentTxOuts);
    case 'issue':
      return validateIssue(transaction, state);
    case 'swap':
      return validateSwap(transaction, state.unspentTxOuts, state.pool);
    case 'addLiquidity':
      return validateAddLiquidity(transaction, state.unspentTxOuts, state.pool);
    case 'removeLiquidity':
      return validateRemoveLiquidity(transaction, state.unspentTxOuts, state.pool, state.lpShares);
    default:
      console.log(`rejecting tx: unknown kind ${String(transaction.kind)}`);
      return false;
  }
};

// Apply one already-validated transaction, returning the next state. Every kind
// removes its consumed inputs and adds its signed outputs; typed kinds also
// mutate the pool / LP shares and may append protocol-derived outputs.
export const applyTransaction = (
  transaction: Transaction,
  state: LedgerState,
): LedgerState => {
  const consumed = new Set(
    transaction.txIns
      .filter((txIn) => txIn.txOutId !== '')
      .map((txIn) => `${txIn.txOutId}:${txIn.txOutIndex}`),
  );
  const survivingUtxos = state.unspentTxOuts.filter(
    (u) => !consumed.has(`${u.txOutId}:${u.txOutIndex}`),
  );
  const signedOutputs = transaction.txOuts.map(
    (out, index) =>
      new UnspentTxOut(transaction.id, index, out.address, out.amount, out.assetId),
  );

  let delta: AmmDelta = { pool: state.pool, lpShares: state.lpShares, extraOutputs: [] };
  if (transaction.kind === 'swap') {
    delta = applySwap(transaction, state.unspentTxOuts, state.pool, state.lpShares);
  } else if (transaction.kind === 'addLiquidity') {
    delta = applyAddLiquidity(transaction, state.unspentTxOuts, state.pool, state.lpShares);
  } else if (transaction.kind === 'removeLiquidity') {
    delta = applyRemoveLiquidity(transaction, state.unspentTxOuts, state.pool, state.lpShares);
  }

  return {
    unspentTxOuts: [...survivingUtxos, ...signedOutputs, ...delta.extraOutputs],
    pool: delta.pool,
    lpShares: delta.lpShares,
  };
};

// The block-level state transition: validate every transaction against the
// running state (applied in order, so AMM trades see each other's price
// impact), total the fees, check the coinbase, and return the new state — or
// null if anything is invalid, leaving the old state untouched.
export const processTransactions = (
  transactions: readonly Transaction[],
  startState: LedgerState,
  blockIndex: number,
): LedgerState | null => {
  if (transactions.length === 0) {
    console.log('block has no transactions');
    return null;
  }
  if (hasDuplicateTxIns(transactions)) {
    return null;
  }
  let state = cloneLedger(startState);
  let totalFees = 0;
  for (const transaction of transactions.slice(1)) {
    if (!validateStandaloneTransaction(transaction, state)) {
      return null;
    }
    if (transaction.kind === 'transfer') {
      totalFees += getTransactionFee(transaction, state.unspentTxOuts);
    }
    state = applyTransaction(transaction, state);
  }
  const coinbase = transactions[0];
  if (!validateCoinbaseTransaction(coinbase, blockIndex, totalFees)) {
    return null;
  }
  return applyTransaction(coinbase as Transaction, state);
};
