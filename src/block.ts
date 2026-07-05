import { sha256 } from './crypto.ts';
import type { Transaction } from './transaction.ts';

export class Block {
  readonly index: number;
  readonly hash: string;
  readonly previousHash: string;
  readonly timestamp: number; // unix seconds
  readonly data: Transaction[];
  // Proof-of-Stake fields: who minted this block and under what conditions.
  readonly difficulty: number;
  readonly minterBalance: number;
  readonly minterAddress: string;

  constructor(
    index: number,
    hash: string,
    previousHash: string,
    timestamp: number,
    data: Transaction[],
    difficulty: number,
    minterBalance: number,
    minterAddress: string,
  ) {
    this.index = index;
    this.hash = hash;
    this.previousHash = previousHash;
    this.timestamp = timestamp;
    this.data = data;
    this.difficulty = difficulty;
    this.minterBalance = minterBalance;
    this.minterAddress = minterAddress;
  }
}

export const calculateHash = (
  index: number,
  previousHash: string,
  timestamp: number,
  data: Transaction[],
  difficulty: number,
  minterBalance: number,
  minterAddress: string,
): string =>
  sha256(
    `${index}${previousHash}${timestamp}${JSON.stringify(data)}` +
      `${difficulty}${minterBalance}${minterAddress}`,
  );

export const calculateHashForBlock = (block: Block): string =>
  calculateHash(
    block.index,
    block.previousHash,
    block.timestamp,
    block.data,
    block.difficulty,
    block.minterBalance,
    block.minterAddress,
  );

// Foreign blocks arrive as parsed JSON — verify the shape before trusting fields.
export const isValidBlockStructure = (block: Block): boolean =>
  typeof block.index === 'number' &&
  typeof block.hash === 'string' &&
  typeof block.previousHash === 'string' &&
  typeof block.timestamp === 'number' &&
  Array.isArray(block.data) &&
  typeof block.difficulty === 'number' &&
  typeof block.minterBalance === 'number' &&
  typeof block.minterAddress === 'string';
