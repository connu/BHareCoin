import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  emptyPool,
  getSpotPrice,
  getSwapOutput,
  sharesForDeposit,
} from '../src/amm.ts';
import { emptyLedger, applyTransaction, validateStandaloneTransaction } from '../src/ledger.ts';
import type { LedgerState } from '../src/ledger.ts';
import { COIN, TOKEN, TxOut } from '../src/transaction.ts';
import { buildTx, makeIdentity, utxo } from './helpers.ts';

const pool1k = { reserveCoin: 1000, reserveToken: 1000, totalShares: 1000 };

test('getSwapOutput obeys constant product and charges the fee', () => {
  const out = getSwapOutput(pool1k, COIN, 100);
  // Without a fee, x*y=k gives 1000 - 1000000/1100 ≈ 90.9 → 90. Fee makes it slightly less.
  assert.ok(out > 0 && out < 91, `expected <91, got ${out}`);
  // After the swap, k must not shrink (the fee makes it grow).
  const kBefore = pool1k.reserveCoin * pool1k.reserveToken;
  const kAfter = (pool1k.reserveCoin + 100) * (pool1k.reserveToken - out);
  assert.ok(kAfter >= kBefore, 'constant product must not decrease');
});

test('swap output is monotonic in input size (more in, more out)', () => {
  assert.ok(getSwapOutput(pool1k, COIN, 200) > getSwapOutput(pool1k, COIN, 100));
});

test('larger trades suffer worse price (slippage)', () => {
  const small = getSwapOutput(pool1k, COIN, 10);
  const big = getSwapOutput(pool1k, COIN, 500);
  const priceSmall = small / 10;
  const priceBig = big / 500;
  assert.ok(priceBig < priceSmall, 'big trade should get fewer tokens per coin');
});

test('a COIN->TOKEN->COIN round trip loses the fee', () => {
  const tokenOut = getSwapOutput(pool1k, COIN, 100);
  const poolAfter = {
    reserveCoin: pool1k.reserveCoin + 100,
    reserveToken: pool1k.reserveToken - tokenOut,
    totalShares: pool1k.totalShares,
  };
  const coinBack = getSwapOutput(poolAfter, TOKEN, tokenOut);
  assert.ok(coinBack < 100, `round trip should lose fee: got ${coinBack} back from 100`);
});

test('sharesForDeposit: first provider gets sqrt(coin*token)', () => {
  assert.equal(sharesForDeposit(emptyPool(), 400, 900), 600); // sqrt(360000)
});

test('getSpotPrice is reserveCoin / reserveToken', () => {
  assert.equal(getSpotPrice({ reserveCoin: 300, reserveToken: 150, totalShares: 1 }), 2);
});

test('a signed swap validates and applies, updating pool and paying out', () => {
  const trader = makeIdentity();
  const state: LedgerState = {
    unspentTxOuts: [utxo('u1', 0, trader.address, 100, COIN)],
    pool: { ...pool1k },
    lpShares: new Map(),
  };
  // Swap 50 COIN in; 50 change back; expect protocol TOKEN out.
  const expectedOut = getSwapOutput(state.pool, COIN, 50);
  const swap = buildTx(
    trader.priv,
    [{ txOutId: 'u1', txOutIndex: 0 }],
    [new TxOut(trader.address, 50, COIN)],
    'swap',
    { assetIn: COIN, amountIn: 50, minAmountOut: 0 },
  );
  assert.ok(validateStandaloneTransaction(swap, state), 'swap should validate');
  const next = applyTransaction(swap, state);
  assert.equal(next.pool.reserveCoin, 1050);
  assert.equal(next.pool.reserveToken, 1000 - expectedOut);
  const received = next.unspentTxOuts.find((u) => u.assetId === TOKEN && u.address === trader.address);
  assert.equal(received?.amount, expectedOut, 'trader should receive the swap output');
});

test('a swap failing its slippage minimum is rejected', () => {
  const trader = makeIdentity();
  const state: LedgerState = {
    unspentTxOuts: [utxo('u1', 0, trader.address, 100, COIN)],
    pool: { ...pool1k },
    lpShares: new Map(),
  };
  const swap = buildTx(
    trader.priv,
    [{ txOutId: 'u1', txOutIndex: 0 }],
    [new TxOut(trader.address, 50, COIN)],
    'swap',
    { assetIn: COIN, amountIn: 50, minAmountOut: 999999 }, // impossible
  );
  assert.equal(validateStandaloneTransaction(swap, state), false);
});
