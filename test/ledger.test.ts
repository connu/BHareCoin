import assert from 'node:assert/strict';
import { test } from 'node:test';
import { getCumulativeReward } from '../src/monetary.ts';
import { getTotalSupply } from '../src/economics.ts';
import { emptyLedger, processTransactions, getTokenSupply } from '../src/ledger.ts';
import {
  COIN,
  TOKEN,
  TOKEN_MAX_SUPPLY,
  getCoinbaseTransaction,
  getTransactionFee,
  validateTransaction,
  TxOut,
} from '../src/transaction.ts';
import { buildTx, makeIdentity, utxo } from './helpers.ts';

test('transfer conserves value per asset and computes the fee', () => {
  const a = makeIdentity();
  const b = makeIdentity();
  const utxos = [utxo('c1', 0, a.address, 100, COIN)];
  const tx = buildTx(
    a.priv,
    [{ txOutId: 'c1', txOutIndex: 0 }],
    [new TxOut(b.address, 60, COIN), new TxOut(a.address, 30, COIN)],
  );
  assert.ok(validateTransaction(tx, utxos));
  assert.equal(getTransactionFee(tx, utxos), 10);
});

test('a transfer that creates coins is rejected', () => {
  const a = makeIdentity();
  const b = makeIdentity();
  const utxos = [utxo('c1', 0, a.address, 100, COIN)];
  const tx = buildTx(
    a.priv,
    [{ txOutId: 'c1', txOutIndex: 0 }],
    [new TxOut(b.address, 200, COIN)], // out > in
  );
  assert.equal(validateTransaction(tx, utxos), false);
});

test('TOKEN must balance exactly (no token fee/burn)', () => {
  const a = makeIdentity();
  const b = makeIdentity();
  const utxos = [utxo('t1', 0, a.address, 100, TOKEN)];
  const burn = buildTx(
    a.priv,
    [{ txOutId: 't1', txOutIndex: 0 }],
    [new TxOut(b.address, 90, TOKEN)], // 10 TOKEN unaccounted
  );
  assert.equal(validateTransaction(burn, utxos), false);
});

test('coinbase pays exactly reward+fees and supply matches the schedule', () => {
  const minter = makeIdentity();
  const coinbase = getCoinbaseTransaction(minter.address, 1, 0);
  const state = processTransactions([coinbase], emptyLedger(), 1);
  assert.ok(state !== null);
  assert.equal(getTotalSupply(state.unspentTxOuts, state.pool.reserveCoin), 50);
  assert.equal(getTotalSupply(state.unspentTxOuts, state.pool.reserveCoin), getCumulativeReward(1));
});

test('a block with a wrong coinbase amount is rejected', () => {
  const minter = makeIdentity();
  // Hand-craft a coinbase paying 999 instead of the 50 reward.
  const bad = buildTx(minter.priv, [{ txOutId: '', txOutIndex: 1 }], [new TxOut(minter.address, 999, COIN)]);
  assert.equal(processTransactions([bad], emptyLedger(), 1), null);
});

test('token issuance is capped', () => {
  const a = makeIdentity();
  const state = { unspentTxOuts: [utxo('c1', 0, a.address, 10, COIN)], pool: { reserveCoin: 0, reserveToken: 0, totalShares: 0 }, lpShares: new Map<string, number>() };
  const overCap = buildTx(
    a.priv,
    [{ txOutId: 'c1', txOutIndex: 0 }],
    [new TxOut(a.address, 10, COIN), new TxOut(a.address, TOKEN_MAX_SUPPLY + 1, TOKEN)],
    'issue',
    {},
  );
  const coinbase = getCoinbaseTransaction(a.address, 1, 0);
  assert.equal(processTransactions([coinbase, overCap], state, 1), null);
  assert.equal(getTokenSupply(state), 0);
});
