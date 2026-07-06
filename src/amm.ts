// The automated market maker (AMM): a constant-product liquidity pool, the same
// mechanism as Uniswap. There is no order book and no counterparty — you trade
// against a pool of reserves, and the price is whatever keeps the product of the
// reserves constant. Arbitrageurs keep that price honest (see docs/lecture 10).
//
// Design note: a swap is cross-asset (COIN in, TOKEN out), so it cannot obey the
// per-asset conservation rule ordinary transfers do — the pool absorbs the
// difference. So AMM transactions are part-UTXO (their inputs and change are
// signed like any tx) and part-account-model (the received amount and LP shares
// are DERIVED by the protocol from pool state, not chosen by the sender). Every
// node computes the same result, so consensus holds.

import { getAuthorisedSender, COIN, TOKEN, sumInputs, sumOutputs, UnspentTxOut } from './transaction.ts';
import type { Transaction } from './transaction.ts';

export const POOL_FEE_BPS = 30; // 0.3% fee, kept in the pool for liquidity providers

export interface Pool {
  reserveCoin: number;
  reserveToken: number;
  totalShares: number;
}

export const emptyPool = (): Pool => ({
  reserveCoin: 0,
  reserveToken: 0,
  totalShares: 0,
});

export type LpShares = Map<string, number>;

// Spot price = COIN per TOKEN = ratio of reserves. This is the "marginal" price
// for an infinitely small trade; real trades move it (slippage).
export const getSpotPrice = (pool: Pool): number =>
  pool.reserveToken > 0 ? pool.reserveCoin / pool.reserveToken : 0;

// Constant-product output: (x + Δx·(1−fee)) · (y − Δy) = x·y, solved for Δy.
export const getSwapOutput = (
  pool: Pool,
  assetIn: string,
  amountIn: number,
): number => {
  const [reserveIn, reserveOut] =
    assetIn === COIN
      ? [pool.reserveCoin, pool.reserveToken]
      : [pool.reserveToken, pool.reserveCoin];
  if (reserveIn <= 0 || reserveOut <= 0 || amountIn <= 0) return 0;
  const amountInWithFee = amountIn * (10000 - POOL_FEE_BPS);
  return Math.floor(
    (amountInWithFee * reserveOut) / (reserveIn * 10000 + amountInWithFee),
  );
};

const num = (transaction: Transaction, key: string): number =>
  Number(transaction.params[key]);

// ---- SWAP ----

export const validateSwap = (
  transaction: Transaction,
  unspentTxOuts: readonly UnspentTxOut[],
  pool: Pool,
): boolean => {
  const sender = getAuthorisedSender(transaction, unspentTxOuts);
  if (sender === null) {
    console.log('swap: unauthorised or mixed-owner inputs');
    return false;
  }
  const assetIn = String(transaction.params.assetIn);
  const amountIn = num(transaction, 'amountIn');
  const minOut = num(transaction, 'minAmountOut');
  if (assetIn !== COIN && assetIn !== TOKEN) return false;
  if (!Number.isInteger(amountIn) || amountIn <= 0) return false;
  if (!Number.isInteger(minOut) || minOut < 0) return false;
  const assetOut = assetIn === COIN ? TOKEN : COIN;

  // Inputs must all be the input asset; signed outputs are only change of that
  // asset back to the sender (the received asset is appended by the protocol).
  if (sumInputs(transaction, unspentTxOuts, assetOut) !== 0) {
    console.log('swap: inputs must be a single asset');
    return false;
  }
  if (transaction.txOuts.some((o) => o.assetId !== assetIn || o.address !== sender)) {
    console.log('swap: signed outputs must be sender change in the input asset');
    return false;
  }
  const paidIn = sumInputs(transaction, unspentTxOuts, assetIn) - sumOutputs(transaction, assetIn);
  if (paidIn !== amountIn) {
    console.log(`swap: net input ${paidIn} does not match amountIn ${amountIn}`);
    return false;
  }
  if (pool.reserveCoin <= 0 || pool.reserveToken <= 0) {
    console.log('swap: pool has no liquidity');
    return false;
  }
  const out = getSwapOutput(pool, assetIn, amountIn);
  const reserveOut = assetOut === COIN ? pool.reserveCoin : pool.reserveToken;
  if (out <= 0 || out >= reserveOut) {
    console.log('swap: output not producible from reserves');
    return false;
  }
  if (out < minOut) {
    console.log(`swap: slippage — output ${out} below minimum ${minOut}`);
    return false;
  }
  return true;
};

export interface AmmDelta {
  pool: Pool;
  lpShares: LpShares;
  extraOutputs: UnspentTxOut[]; // protocol-derived outputs appended to the tx
}

export const applySwap = (
  transaction: Transaction,
  unspentTxOuts: readonly UnspentTxOut[],
  pool: Pool,
  lpShares: LpShares,
): AmmDelta => {
  const sender = getAuthorisedSender(transaction, unspentTxOuts) as string;
  const assetIn = String(transaction.params.assetIn);
  const amountIn = num(transaction, 'amountIn');
  const assetOut = assetIn === COIN ? TOKEN : COIN;
  const out = getSwapOutput(pool, assetIn, amountIn);
  const newPool: Pool =
    assetIn === COIN
      ? { reserveCoin: pool.reserveCoin + amountIn, reserveToken: pool.reserveToken - out, totalShares: pool.totalShares }
      : { reserveCoin: pool.reserveCoin - out, reserveToken: pool.reserveToken + amountIn, totalShares: pool.totalShares };
  const extraOutputs = [
    new UnspentTxOut(transaction.id, transaction.txOuts.length, sender, out, assetOut),
  ];
  return { pool: newPool, lpShares, extraOutputs };
};

// ---- ADD LIQUIDITY ----

// Shares minted for a deposit. The first provider sets the price and gets
// sqrt(coin·token) shares; later providers must match the pool ratio and get
// shares proportional to the liquidity they add.
export const sharesForDeposit = (
  pool: Pool,
  amountCoin: number,
  amountToken: number,
): number =>
  pool.totalShares === 0
    ? Math.floor(Math.sqrt(amountCoin * amountToken))
    : Math.floor((amountToken * pool.totalShares) / pool.reserveToken);

export const validateAddLiquidity = (
  transaction: Transaction,
  unspentTxOuts: readonly UnspentTxOut[],
  pool: Pool,
): boolean => {
  const sender = getAuthorisedSender(transaction, unspentTxOuts);
  if (sender === null) {
    console.log('addLiquidity: unauthorised or mixed-owner inputs');
    return false;
  }
  const amountCoin = num(transaction, 'amountCoin');
  const amountToken = num(transaction, 'amountToken');
  if (!Number.isInteger(amountCoin) || amountCoin <= 0) return false;
  if (!Number.isInteger(amountToken) || amountToken <= 0) return false;
  if (transaction.txOuts.some((o) => o.address !== sender || (o.assetId !== COIN && o.assetId !== TOKEN))) {
    console.log('addLiquidity: signed outputs must be sender change');
    return false;
  }
  const netCoin = sumInputs(transaction, unspentTxOuts, COIN) - sumOutputs(transaction, COIN);
  const netToken = sumInputs(transaction, unspentTxOuts, TOKEN) - sumOutputs(transaction, TOKEN);
  if (netCoin !== amountCoin || netToken !== amountToken) {
    console.log('addLiquidity: net inputs do not match declared amounts');
    return false;
  }
  if (pool.totalShares > 0) {
    const expectedCoin = Math.floor((amountToken * pool.reserveCoin) / pool.reserveToken);
    if (amountCoin !== expectedCoin) {
      console.log(`addLiquidity: must match pool ratio (expected ${expectedCoin} COIN)`);
      return false;
    }
  }
  if (sharesForDeposit(pool, amountCoin, amountToken) <= 0) {
    console.log('addLiquidity: deposit too small to mint any shares');
    return false;
  }
  return true;
};

export const applyAddLiquidity = (
  transaction: Transaction,
  unspentTxOuts: readonly UnspentTxOut[],
  pool: Pool,
  lpShares: LpShares,
): AmmDelta => {
  const sender = getAuthorisedSender(transaction, unspentTxOuts) as string;
  const amountCoin = num(transaction, 'amountCoin');
  const amountToken = num(transaction, 'amountToken');
  const minted = sharesForDeposit(pool, amountCoin, amountToken);
  const newPool: Pool = {
    reserveCoin: pool.reserveCoin + amountCoin,
    reserveToken: pool.reserveToken + amountToken,
    totalShares: pool.totalShares + minted,
  };
  const newShares: LpShares = new Map(lpShares);
  newShares.set(sender, (newShares.get(sender) ?? 0) + minted);
  return { pool: newPool, lpShares: newShares, extraOutputs: [] };
};

// ---- REMOVE LIQUIDITY ----

export const validateRemoveLiquidity = (
  transaction: Transaction,
  unspentTxOuts: readonly UnspentTxOut[],
  pool: Pool,
  lpShares: LpShares,
): boolean => {
  const sender = getAuthorisedSender(transaction, unspentTxOuts);
  if (sender === null) {
    console.log('removeLiquidity: unauthorised inputs');
    return false;
  }
  const shares = num(transaction, 'shares');
  if (!Number.isInteger(shares) || shares <= 0) return false;
  if (pool.totalShares <= 0) return false;
  if ((lpShares.get(sender) ?? 0) < shares) {
    console.log('removeLiquidity: insufficient LP shares');
    return false;
  }
  // Authenticate with a COIN input that is returned to the sender in full — the
  // withdrawn COIN and TOKEN are appended by the protocol.
  const coinIn = sumInputs(transaction, unspentTxOuts, COIN);
  const coinOutChange = sumOutputs(transaction, COIN);
  if (coinIn <= 0 || coinIn !== coinOutChange) {
    console.log('removeLiquidity: needs a COIN input returned unspent as change');
    return false;
  }
  if (sumInputs(transaction, unspentTxOuts, TOKEN) !== 0 || sumOutputs(transaction, TOKEN) !== 0) {
    console.log('removeLiquidity: signed part must be COIN change only');
    return false;
  }
  if (transaction.txOuts.some((o) => o.address !== sender)) {
    console.log('removeLiquidity: change must return to sender');
    return false;
  }
  return true;
};

export const applyRemoveLiquidity = (
  transaction: Transaction,
  unspentTxOuts: readonly UnspentTxOut[],
  pool: Pool,
  lpShares: LpShares,
): AmmDelta => {
  const sender = getAuthorisedSender(transaction, unspentTxOuts) as string;
  const shares = num(transaction, 'shares');
  const coinOut = Math.floor((shares * pool.reserveCoin) / pool.totalShares);
  const tokenOut = Math.floor((shares * pool.reserveToken) / pool.totalShares);
  const newPool: Pool = {
    reserveCoin: pool.reserveCoin - coinOut,
    reserveToken: pool.reserveToken - tokenOut,
    totalShares: pool.totalShares - shares,
  };
  const newShares: LpShares = new Map(lpShares);
  newShares.set(sender, (newShares.get(sender) ?? 0) - shares);
  const extraOutputs: UnspentTxOut[] = [];
  let index = transaction.txOuts.length;
  if (coinOut > 0) extraOutputs.push(new UnspentTxOut(transaction.id, index++, sender, coinOut, COIN));
  if (tokenOut > 0) extraOutputs.push(new UnspentTxOut(transaction.id, index++, sender, tokenOut, TOKEN));
  return { pool: newPool, lpShares: newShares, extraOutputs };
};
