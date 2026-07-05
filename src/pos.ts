import { sha256 } from './crypto.ts';

export const BLOCK_GENERATION_INTERVAL = 10; // target seconds between blocks
export const DIFFICULTY_ADJUSTMENT_INTERVAL = 10; // blocks between adjustments

// The Proof-of-Stake lottery (NaivecoinStake style):
//
//   SHA256(previousHash + address + timestamp)  <=  2^256 * (balance + 1) / difficulty
//
// The left side is an unpredictable but deterministic number the staker cannot
// grind (their only free variable is the timestamp, one try per second). The
// right side — the target — grows with the staker's balance: more coins, more
// winning tickets. The +1 is an educational bootstrap so a coinless node can
// still occasionally mint (otherwise no coins could ever enter circulation).
export const isBlockStakingValid = (
  previousHash: string,
  minterAddress: string,
  timestamp: number,
  minterBalance: number,
  difficulty: number,
): boolean => {
  if (difficulty < 1 || !Number.isInteger(difficulty)) {
    return false;
  }
  const target =
    (2n ** 256n * BigInt(minterBalance + 1)) / BigInt(difficulty);
  const stakingHash = BigInt(
    `0x${sha256(`${previousHash}${minterAddress}${timestamp}`)}`,
  );
  return stakingHash <= target;
};
