// Monetary policy lives in one place so every node agrees on it exactly — a
// disagreement here would be a chain split. This is the synthetic economy's
// "central bank charter": a fixed, transparent, algorithmic money supply.

export const INITIAL_BLOCK_REWARD = 50;

// Blocks between reward halvings. Deliberately small (Bitcoin's is 210,000) so
// you can actually WATCH the supply curve bend during a session.
export const HALVING_INTERVAL = 50;

// The block subsidy: newly minted coins paid to the minter. Halves every
// interval, so the total money supply approaches a hard cap — disinflation by
// arithmetic, not by decree.
export const getBlockReward = (blockIndex: number): number => {
  if (blockIndex <= 0) return 0; // genesis mints nothing
  const halvings = Math.floor((blockIndex - 1) / HALVING_INTERVAL);
  if (halvings >= 52) return 0; // subsidy has rounded to zero by here
  return Math.floor(INITIAL_BLOCK_REWARD / 2 ** halvings);
};

// Total coins minted by subsidy after reaching a given height. Fees don't
// appear here: a fee moves existing coins to the minter, it never creates any.
export const getCumulativeReward = (height: number): number => {
  let total = 0;
  for (let i = 1; i <= height; i++) {
    total += getBlockReward(i);
  }
  return total;
};

// Blocks until the next halving, for the UI countdown.
export const blocksUntilNextHalving = (blockIndex: number): number => {
  const next = (Math.floor((blockIndex - 1) / HALVING_INTERVAL) + 1) * HALVING_INTERVAL + 1;
  return Math.max(0, next - blockIndex - 1);
};

// The asymptotic hard cap: sum the subsidy across every halving era until it
// rounds to zero. Bitcoin's equivalent is the famous "21 million".
export const getMaxSupply = (): number => {
  let total = 0;
  for (let era = 0; era < 52; era++) {
    const reward = Math.floor(INITIAL_BLOCK_REWARD / 2 ** era);
    if (reward === 0) break;
    total += reward * HALVING_INTERVAL;
  }
  return total;
};
