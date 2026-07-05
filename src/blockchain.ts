import {
  Block,
  calculateHash,
  calculateHashForBlock,
  isValidBlockStructure,
} from './block.ts';
import {
  BLOCK_GENERATION_INTERVAL,
  DIFFICULTY_ADJUSTMENT_INTERVAL,
  isBlockStakingValid,
} from './pos.ts';
import type { Transaction, UnspentTxOut } from './transaction.ts';
import {
  getBalance,
  getCoinbaseTransaction,
  isValidTransactionStructure,
  processTransactions,
} from './transaction.ts';
import type { TransactionPool } from './transactionPool.ts';
import type { Wallet } from './wallet.ts';

const GENESIS_TIMESTAMP = 1465154705;

// The hard-coded anchor of trust. Every node must have this exact block, so
// its fields (including the placeholder minter address) are constants.
const genesisBlock = new Block(
  0,
  calculateHash(0, '', GENESIS_TIMESTAMP, [], 1, 0, 'genesis'),
  '',
  GENESIS_TIMESTAMP,
  [],
  1,
  0,
  'genesis',
);

const getCurrentTimestamp = (): number => Math.round(Date.now() / 1000);

export const isValidNewBlock = (
  newBlock: Block,
  previousBlock: Block,
  unspentTxOuts: readonly UnspentTxOut[],
): boolean => {
  if (!isValidBlockStructure(newBlock)) {
    console.log('invalid block: malformed structure');
    return false;
  }
  if (!newBlock.data.every(isValidTransactionStructure)) {
    console.log('invalid block: malformed transaction structure');
    return false;
  }
  if (newBlock.index !== previousBlock.index + 1) {
    console.log(`invalid index: expected ${previousBlock.index + 1}`);
    return false;
  }
  if (newBlock.previousHash !== previousBlock.hash) {
    console.log('invalid previousHash: block does not extend the real parent');
    return false;
  }
  // Timestamps feed the staking lottery, so bound them: at most 60s in the
  // future, and no more than 60s before the parent (loose clock tolerance).
  if (
    newBlock.timestamp <= previousBlock.timestamp - 60 ||
    newBlock.timestamp >= getCurrentTimestamp() + 60
  ) {
    console.log('invalid timestamp: outside the allowed window');
    return false;
  }
  if (calculateHashForBlock(newBlock) !== newBlock.hash) {
    console.log('invalid hash: contents do not hash to the claimed value');
    return false;
  }
  // The minter cannot inflate their claimed stake: check it against the ledger.
  if (
    newBlock.minterAddress !== 'genesis' &&
    getBalance(newBlock.minterAddress, unspentTxOuts) !== newBlock.minterBalance
  ) {
    console.log('invalid minterBalance: does not match the ledger');
    return false;
  }
  if (
    !isBlockStakingValid(
      newBlock.previousHash,
      newBlock.minterAddress,
      newBlock.timestamp,
      newBlock.minterBalance,
      newBlock.difficulty,
    )
  ) {
    console.log('invalid block: staking lottery ticket does not win');
    return false;
  }
  return true;
};

export class Blockchain {
  private chain: Block[] = [genesisBlock];
  private unspentTxOuts: UnspentTxOut[] = [];
  private readonly pool: TransactionPool;

  constructor(pool: TransactionPool) {
    this.pool = pool;
  }

  getBlocks(): readonly Block[] {
    return this.chain;
  }

  getLatestBlock(): Block {
    const latest = this.chain.at(-1);
    if (latest === undefined) {
      throw new Error('invariant violated: blockchain must never be empty');
    }
    return latest;
  }

  getUnspentTxOuts(): readonly UnspentTxOut[] {
    return this.unspentTxOuts;
  }

  // Difficulty rises when the last 10 blocks came faster than the 10s target,
  // and falls when they came slower — keeping block production steady no
  // matter how much stake is participating.
  getDifficulty(): number {
    const latest = this.getLatestBlock();
    if (
      latest.index % DIFFICULTY_ADJUSTMENT_INTERVAL !== 0 ||
      latest.index === 0
    ) {
      return latest.difficulty;
    }
    const previousAdjustment =
      this.chain[this.chain.length - 1 - DIFFICULTY_ADJUSTMENT_INTERVAL];
    if (previousAdjustment === undefined) {
      return latest.difficulty;
    }
    const timeExpected =
      BLOCK_GENERATION_INTERVAL * DIFFICULTY_ADJUSTMENT_INTERVAL;
    const timeTaken = latest.timestamp - previousAdjustment.timestamp;
    if (timeTaken < timeExpected / 2) {
      return previousAdjustment.difficulty * 2;
    }
    if (timeTaken > timeExpected * 2) {
      return Math.max(1, Math.floor(previousAdjustment.difficulty / 2));
    }
    return previousAdjustment.difficulty;
  }

  // The single front door: validate the block, validate and apply its
  // transactions, then update the ledger and prune the pool.
  addBlock(newBlock: Block): boolean {
    if (!isValidNewBlock(newBlock, this.getLatestBlock(), this.unspentTxOuts)) {
      return false;
    }
    const updatedUnspent = processTransactions(
      newBlock.data,
      this.unspentTxOuts,
      newBlock.index,
    );
    if (updatedUnspent === null) {
      console.log('invalid block: transactions failed validation');
      return false;
    }
    this.chain.push(newBlock);
    this.unspentTxOuts = updatedUnspent;
    this.pool.update(this.unspentTxOuts);
    return true;
  }

  // One Proof-of-Stake lottery attempt for the current second. Returns the
  // freshly minted block if our ticket won, null otherwise.
  attemptToMintBlock(wallet: Wallet): Block | null {
    const previousBlock = this.getLatestBlock();
    const minterAddress = wallet.getAddress();
    const minterBalance = wallet.getBalance(this.unspentTxOuts);
    const difficulty = this.getDifficulty();
    const timestamp = getCurrentTimestamp();

    if (
      !isBlockStakingValid(
        previousBlock.hash,
        minterAddress,
        timestamp,
        minterBalance,
        difficulty,
      )
    ) {
      return null;
    }

    const index = previousBlock.index + 1;
    const data: Transaction[] = [
      getCoinbaseTransaction(minterAddress, index),
      ...this.pool.getTransactions(),
    ];
    const hash = calculateHash(
      index,
      previousBlock.hash,
      timestamp,
      data,
      difficulty,
      minterBalance,
      minterAddress,
    );
    const newBlock = new Block(
      index,
      hash,
      previousBlock.hash,
      timestamp,
      data,
      difficulty,
      minterBalance,
      minterAddress,
    );
    if (!this.addBlock(newBlock)) {
      throw new Error('invariant violated: locally minted block was rejected');
    }
    return newBlock;
  }

  // Fork choice: the chain backed by the most accumulated difficulty wins —
  // NOT the longest one. Length can be faked with easy blocks; total
  // difficulty measures how much stake-weighted "work" a chain represents.
  replaceChain(newChain: readonly Block[]): boolean {
    const rebuiltUnspent = this.validateChainAndBuildUnspent(newChain);
    if (rebuiltUnspent === null) {
      console.log('rejecting received chain: it is invalid');
      return false;
    }
    if (
      cumulativeDifficulty(newChain) <= cumulativeDifficulty(this.chain)
    ) {
      console.log('rejecting received chain: not more cumulative difficulty');
      return false;
    }
    console.log('received chain wins: replacing our chain');
    this.chain = [...newChain];
    this.unspentTxOuts = rebuiltUnspent;
    this.pool.update(this.unspentTxOuts);
    return true;
  }

  // Replay a foreign chain from genesis, validating every block and every
  // transaction, rebuilding the ledger as we go. Returns the final ledger,
  // or null if anything is wrong.
  private validateChainAndBuildUnspent(
    chain: readonly Block[],
  ): UnspentTxOut[] | null {
    const first = chain[0];
    if (
      first === undefined ||
      JSON.stringify(first) !== JSON.stringify(genesisBlock)
    ) {
      console.log('invalid chain: genesis block does not match');
      return null;
    }
    let unspent: UnspentTxOut[] = [];
    for (let i = 1; i < chain.length; i++) {
      const block = chain[i];
      const previous = chain[i - 1];
      if (block === undefined || previous === undefined) {
        return null;
      }
      if (!isValidNewBlock(block, previous, unspent)) {
        return null;
      }
      const updated = processTransactions(block.data, unspent, block.index);
      if (updated === null) {
        return null;
      }
      unspent = updated;
    }
    return unspent;
  }
}

const cumulativeDifficulty = (chain: readonly Block[]): number =>
  chain.reduce((sum, block) => sum + block.difficulty, 0);
