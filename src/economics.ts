// Pure analytics over the chain and ledger. None of this affects consensus —
// it's the macroeconomist's view of the synthetic economy, the kind of
// instrumentation a real chain can only approximate with off-chain indexers.

import { getSpotPrice } from './amm.ts';
import type { Block } from './block.ts';
import { emptyLedger, processTransactions } from './ledger.ts';
import { COIN } from './transaction.ts';
import type { Transaction, UnspentTxOut } from './transaction.ts';
import {
  blocksUntilNextHalving,
  getBlockReward,
  getCumulativeReward,
  getMaxSupply,
  HALVING_INTERVAL,
} from './monetary.ts';

export interface AddressBalance {
  address: string;
  balance: number;
  label?: string;
}

const isCoinbase = (transaction: Transaction): boolean =>
  transaction.txIns.length === 1 && transaction.txIns[0]?.txOutId === '';

// Wealth is measured in COIN (the native money); TOKEN is a separate asset and
// is excluded from supply, balances, and inequality figures.
export const getBalancesByAddress = (
  unspentTxOuts: readonly UnspentTxOut[],
): Map<string, number> => {
  const balances = new Map<string, number>();
  for (const uTxO of unspentTxOuts) {
    if (uTxO.assetId !== COIN) continue;
    balances.set(uTxO.address, (balances.get(uTxO.address) ?? 0) + uTxO.amount);
  }
  return balances;
};

export const getRichList = (
  unspentTxOuts: readonly UnspentTxOut[],
  labels: ReadonlyMap<string, string>,
  topN = 15,
): AddressBalance[] =>
  [...getBalancesByAddress(unspentTxOuts)]
    .map(([address, balance]) => {
      const label = labels.get(address);
      return label === undefined
        ? { address, balance }
        : { address, balance, label };
    })
    .sort((a, b) => b.balance - a.balance)
    .slice(0, topN);

// Total COIN in existence = coins in wallets PLUS coins locked in the AMM pool.
// Pool-locked COIN still exists, so it must be counted for the supply identity
// (total COIN == cumulative subsidy) to hold once liquidity is provided.
export const getTotalSupply = (
  unspentTxOuts: readonly UnspentTxOut[],
  poolCoinReserve = 0,
): number =>
  unspentTxOuts
    .filter((uTxO) => uTxO.assetId === COIN)
    .reduce((sum, uTxO) => sum + uTxO.amount, 0) + poolCoinReserve;

// The Gini coefficient: 0 = perfect equality (everyone holds the same),
// 1 = one address holds everything. The canonical measure of inequality, and
// something you can watch move in real time here as the economy runs.
export const getGini = (balances: readonly number[]): number => {
  const positive = balances.filter((b) => b > 0).sort((a, b) => a - b);
  const n = positive.length;
  if (n === 0) return 0;
  const total = positive.reduce((sum, b) => sum + b, 0);
  if (total === 0) return 0;
  // G = (2 * Σ i*xᵢ) / (n * Σ xᵢ)  −  (n + 1) / n , for i = 1..n ascending.
  const weighted = positive.reduce((sum, b, i) => sum + (i + 1) * b, 0);
  return (2 * weighted) / (n * total) - (n + 1) / n;
};

// The Lorenz curve: for the poorest p% of holders, what share of total wealth
// do they own? The diagonal is perfect equality; the gap below it is the Gini.
export const getLorenzCurve = (
  balances: readonly number[],
): Array<{ population: number; wealth: number }> => {
  const positive = balances.filter((b) => b > 0).sort((a, b) => a - b);
  const n = positive.length;
  const total = positive.reduce((sum, b) => sum + b, 0);
  const points = [{ population: 0, wealth: 0 }];
  if (n === 0 || total === 0) return points;
  let cumulative = 0;
  positive.forEach((b, i) => {
    cumulative += b;
    points.push({ population: (i + 1) / n, wealth: cumulative / total });
  });
  return points;
};

// Fees collected in a block = coinbase payout − block subsidy. Clean, because
// the coinbase output is exactly reward+fees by construction.
const getBlockFees = (block: Block): number => {
  const coinbaseOut = block.data[0]?.txOuts[0]?.amount ?? 0;
  return Math.max(0, coinbaseOut - getBlockReward(block.index));
};

// Value moved by ordinary (non-coinbase) transactions in a block — a proxy for
// economic throughput, feeding the velocity-of-money estimate.
const getBlockVolume = (block: Block): number =>
  block.data
    .filter((tx) => !isCoinbase(tx))
    .reduce(
      (sum, tx) => sum + tx.txOuts.reduce((s, out) => s + out.amount, 0),
      0,
    );

export interface SeriesPoint {
  index: number;
  value: number;
}

export interface EconomicHistory {
  supply: SeriesPoint[];
  reward: SeriesPoint[];
  difficulty: SeriesPoint[];
  blockTime: SeriesPoint[];
  fees: SeriesPoint[];
  volume: SeriesPoint[];
}

export const getEconomicHistory = (
  blocks: readonly Block[],
): EconomicHistory => {
  const supply: SeriesPoint[] = [];
  const reward: SeriesPoint[] = [];
  const difficulty: SeriesPoint[] = [];
  const blockTime: SeriesPoint[] = [];
  const fees: SeriesPoint[] = [];
  const volume: SeriesPoint[] = [];

  blocks.forEach((block, i) => {
    supply.push({ index: block.index, value: getCumulativeReward(block.index) });
    reward.push({ index: block.index, value: getBlockReward(block.index) });
    difficulty.push({ index: block.index, value: block.difficulty });
    fees.push({ index: block.index, value: getBlockFees(block) });
    volume.push({ index: block.index, value: getBlockVolume(block) });
    const previous = blocks[i - 1];
    // Skip the genesis→block-1 gap: genesis is dated years ago, so that one
    // interval is astronomically large and would flatten the whole chart.
    if (previous !== undefined && previous.index !== 0) {
      blockTime.push({
        index: block.index,
        value: Math.max(0, block.timestamp - previous.timestamp),
      });
    }
  });

  return { supply, reward, difficulty, blockTime, fees, volume };
};

export interface EconomicSnapshot {
  height: number;
  totalSupply: number;
  maxSupply: number;
  supplyIssuedPct: number;
  blockReward: number;
  halvingInterval: number;
  blocksUntilHalving: number;
  holders: number;
  gini: number;
  avgBlockTime: number;
  totalTransactions: number;
  totalFeesCollected: number;
  issuancePerBlockPct: number;
  velocity: number;
}

export const getEconomicSnapshot = (
  blocks: readonly Block[],
  unspentTxOuts: readonly UnspentTxOut[],
  poolCoinReserve = 0,
): EconomicSnapshot => {
  const latest = blocks[blocks.length - 1];
  const height = latest?.index ?? 0;
  const totalSupply = getTotalSupply(unspentTxOuts, poolCoinReserve);
  const balances = [...getBalancesByAddress(unspentTxOuts).values()];

  // Average interval over the last 20 blocks (recent, not lifetime).
  const recent = blocks.slice(-21);
  const intervals: number[] = [];
  for (let i = 1; i < recent.length; i++) {
    const cur = recent[i];
    const prev = recent[i - 1];
    if (cur && prev) intervals.push(Math.max(0, cur.timestamp - prev.timestamp));
  }
  const avgBlockTime =
    intervals.length > 0
      ? intervals.reduce((a, b) => a + b, 0) / intervals.length
      : 0;

  const totalTransactions = blocks.reduce(
    (sum, block) => sum + block.data.filter((tx) => !isCoinbase(tx)).length,
    0,
  );

  const totalFeesCollected = blocks.reduce(
    (sum, block) => sum + getBlockFees(block),
    0,
  );

  // Newly issued coins per block as a share of current supply. Trends down as
  // supply grows and the subsidy halves — disinflation you can watch.
  const rewardNow = getBlockReward(height);
  const issuancePerBlockPct =
    totalSupply > 0 ? (rewardNow / totalSupply) * 100 : 0;

  // Velocity ≈ value transacted in the recent window ÷ supply, per block.
  const recentVolume = recent
    .filter((tx) => tx)
    .reduce((sum, block) => sum + getBlockVolume(block), 0);
  const velocity = totalSupply > 0 ? recentVolume / totalSupply : 0;

  return {
    height,
    totalSupply,
    maxSupply: getMaxSupply(),
    supplyIssuedPct: (totalSupply / getMaxSupply()) * 100,
    blockReward: rewardNow,
    halvingInterval: HALVING_INTERVAL,
    blocksUntilHalving: blocksUntilNextHalving(height),
    holders: balances.filter((b) => b > 0).length,
    gini: getGini(balances),
    avgBlockTime,
    totalTransactions,
    totalFeesCollected,
    issuancePerBlockPct,
    velocity,
  };
};

export const getLorenz = (
  unspentTxOuts: readonly UnspentTxOut[],
): Array<{ population: number; wealth: number }> =>
  getLorenzCurve([...getBalancesByAddress(unspentTxOuts).values()]);

export interface MarketPoint {
  index: number;
  price: number; // COIN per TOKEN (pool spot price after the block)
  volume: number; // COIN value swapped in the block
  reserveCoin: number;
  reserveToken: number;
}

// Replay the chain to reconstruct the pool price after every block — the market
// analogue of getEconomicHistory. Only samples begin once the pool is seeded.
export const getMarketHistory = (blocks: readonly Block[]): MarketPoint[] => {
  let state = emptyLedger();
  const points: MarketPoint[] = [];
  for (let i = 1; i < blocks.length; i++) {
    const block = blocks[i];
    if (block === undefined) continue;
    const updated = processTransactions(block.data, state, block.index);
    if (updated === null) continue;
    state = updated;
    if (state.pool.totalShares <= 0) continue;
    const price = getSpotPrice(state.pool);
    const volume = block.data
      .filter((tx) => tx.kind === 'swap')
      .reduce((sum, tx) => {
        const amountIn = Number(tx.params.amountIn);
        return sum + (String(tx.params.assetIn) === COIN ? amountIn : Math.round(amountIn * price));
      }, 0);
    points.push({
      index: block.index,
      price,
      volume,
      reserveCoin: state.pool.reserveCoin,
      reserveToken: state.pool.reserveToken,
    });
  }
  return points;
};
