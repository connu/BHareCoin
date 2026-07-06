import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname } from 'node:path';
import { getSwapOutput } from './amm.ts';
import type { Pool } from './amm.ts';
import {
  generatePrivateKey,
  getPublicKeyFromPrivate,
  isValidAddress,
  signMessage,
} from './crypto.ts';
import type { TransactionPool } from './transactionPool.ts';
import {
  COIN,
  getBalance,
  getTransactionId,
  TOKEN,
  Transaction,
  TxIn,
  TxOut,
} from './transaction.ts';
import type { TxKind, TxParams, UnspentTxOut } from './transaction.ts';

export class Wallet {
  private readonly privateKey: string;

  // Loads the private key from disk, or generates and saves a new one.
  constructor(keyFile: string) {
    if (existsSync(keyFile)) {
      const key = readFileSync(keyFile, 'utf8').trim();
      if (!/^[0-9a-f]{64}$/.test(key)) {
        throw new Error(`wallet file ${keyFile} does not contain a valid key`);
      }
      this.privateKey = key;
    } else {
      this.privateKey = generatePrivateKey();
      mkdirSync(dirname(keyFile), { recursive: true });
      writeFileSync(keyFile, `${this.privateKey}\n`);
      console.log(`new wallet created at ${keyFile}`);
    }
  }

  getAddress(): string {
    return getPublicKeyFromPrivate(this.privateKey);
  }

  getBalance(unspentTxOuts: readonly UnspentTxOut[], assetId: string = COIN): number {
    return getBalance(this.getAddress(), unspentTxOuts, assetId);
  }

  // ----- helpers -----

  private pendingSpent(pool: TransactionPool): Set<string> {
    return new Set(
      pool
        .getTransactions()
        .flatMap((transaction) => transaction.txIns)
        .map((txIn) => `${txIn.txOutId}:${txIn.txOutIndex}`),
    );
  }

  // Gather our own unspent outputs of one asset until they cover `target`.
  private select(
    unspentTxOuts: readonly UnspentTxOut[],
    assetId: string,
    target: number,
    spent: Set<string>,
  ): { inputs: UnspentTxOut[]; gathered: number } | null {
    const mine = unspentTxOuts.filter(
      (u) =>
        u.address === this.getAddress() &&
        u.assetId === assetId &&
        !spent.has(`${u.txOutId}:${u.txOutIndex}`),
    );
    const inputs: UnspentTxOut[] = [];
    let gathered = 0;
    for (const u of mine) {
      inputs.push(u);
      gathered += u.amount;
      if (gathered >= target) break;
    }
    return gathered >= target ? { inputs, gathered } : null;
  }

  // Assemble, id, and sign a transaction from selected inputs.
  private assemble(
    inputs: UnspentTxOut[],
    txOuts: TxOut[],
    kind: TxKind,
    params: TxParams,
  ): Transaction {
    const unsigned = inputs.map((u) => new TxIn(u.txOutId, u.txOutIndex, ''));
    const id = getTransactionId(new Transaction('', unsigned, txOuts, kind, params));
    const signed = unsigned.map(
      (txIn) => new TxIn(txIn.txOutId, txIn.txOutIndex, signMessage(this.privateKey, id)),
    );
    return new Transaction(id, signed, txOuts, kind, params);
  }

  // ----- ordinary transfer (any asset; fee always in COIN) -----

  createTransaction(
    receiverAddress: string,
    amount: number,
    unspentTxOuts: readonly UnspentTxOut[],
    pool: TransactionPool,
    fee = 0,
    assetId: string = COIN,
  ): Transaction | null {
    if (!isValidAddress(receiverAddress)) {
      console.log(`cannot send: invalid receiver address ${receiverAddress}`);
      return null;
    }
    if (!Number.isInteger(amount) || amount <= 0 || !Number.isInteger(fee) || fee < 0) {
      console.log('cannot send: invalid amount or fee');
      return null;
    }
    const me = this.getAddress();
    const spent = this.pendingSpent(pool);
    const inputs: UnspentTxOut[] = [];
    const txOuts: TxOut[] = [new TxOut(receiverAddress, amount, assetId)];

    if (assetId === COIN) {
      const picked = this.select(unspentTxOuts, COIN, amount + fee, spent);
      if (picked === null) {
        console.log('cannot send: insufficient COIN balance');
        return null;
      }
      inputs.push(...picked.inputs);
      const change = picked.gathered - amount - fee;
      if (change > 0) txOuts.push(new TxOut(me, change, COIN));
    } else {
      const asset = this.select(unspentTxOuts, assetId, amount, spent);
      if (asset === null) {
        console.log(`cannot send: insufficient ${assetId} balance`);
        return null;
      }
      inputs.push(...asset.inputs);
      const assetChange = asset.gathered - amount;
      if (assetChange > 0) txOuts.push(new TxOut(me, assetChange, assetId));
      if (fee > 0) {
        const coin = this.select(unspentTxOuts, COIN, fee, spent);
        if (coin === null) {
          console.log('cannot send: insufficient COIN for fee');
          return null;
        }
        inputs.push(...coin.inputs);
        const coinChange = coin.gathered - fee;
        if (coinChange > 0) txOuts.push(new TxOut(me, coinChange, COIN));
      }
    }
    return this.assemble(inputs, txOuts, 'transfer', {});
  }

  // ----- AMM: swap one asset for the other against the pool -----

  createSwap(
    assetIn: string,
    amountIn: number,
    unspentTxOuts: readonly UnspentTxOut[],
    pool: TransactionPool,
    poolState: Pool,
    slippageBps = 200,
  ): Transaction | null {
    if ((assetIn !== COIN && assetIn !== TOKEN) || !Number.isInteger(amountIn) || amountIn <= 0) {
      console.log('cannot swap: invalid asset or amount');
      return null;
    }
    const expectedOut = getSwapOutput(poolState, assetIn, amountIn);
    if (expectedOut <= 0) {
      console.log('cannot swap: pool has no liquidity or amount too small');
      return null;
    }
    const spent = this.pendingSpent(pool);
    const picked = this.select(unspentTxOuts, assetIn, amountIn, spent);
    if (picked === null) {
      console.log(`cannot swap: insufficient ${assetIn} balance`);
      return null;
    }
    const me = this.getAddress();
    const change = picked.gathered - amountIn;
    const txOuts = change > 0 ? [new TxOut(me, change, assetIn)] : [];
    const minAmountOut = Math.floor((expectedOut * (10000 - slippageBps)) / 10000);
    return this.assemble(picked.inputs, txOuts, 'swap', {
      assetIn,
      amountIn,
      minAmountOut,
    });
  }

  // ----- AMM: provide liquidity (deposit COIN + TOKEN in pool ratio) -----

  createAddLiquidity(
    amountToken: number,
    unspentTxOuts: readonly UnspentTxOut[],
    pool: TransactionPool,
    poolState: Pool,
    initialCoin?: number,
  ): Transaction | null {
    if (!Number.isInteger(amountToken) || amountToken <= 0) return null;
    const amountCoin =
      poolState.totalShares > 0
        ? Math.floor((amountToken * poolState.reserveCoin) / poolState.reserveToken)
        : initialCoin ?? 0;
    if (!Number.isInteger(amountCoin) || amountCoin <= 0) {
      console.log('cannot add liquidity: invalid COIN amount (set initialCoin for a new pool)');
      return null;
    }
    const me = this.getAddress();
    const spent = this.pendingSpent(pool);
    const coin = this.select(unspentTxOuts, COIN, amountCoin, spent);
    const token = this.select(unspentTxOuts, TOKEN, amountToken, spent);
    if (coin === null || token === null) {
      console.log('cannot add liquidity: insufficient COIN or TOKEN balance');
      return null;
    }
    const txOuts: TxOut[] = [];
    const coinChange = coin.gathered - amountCoin;
    const tokenChange = token.gathered - amountToken;
    if (coinChange > 0) txOuts.push(new TxOut(me, coinChange, COIN));
    if (tokenChange > 0) txOuts.push(new TxOut(me, tokenChange, TOKEN));
    return this.assemble([...coin.inputs, ...token.inputs], txOuts, 'addLiquidity', {
      amountCoin,
      amountToken,
    });
  }

  // ----- AMM: withdraw liquidity (burn shares for COIN + TOKEN) -----

  createRemoveLiquidity(
    shares: number,
    unspentTxOuts: readonly UnspentTxOut[],
    pool: TransactionPool,
  ): Transaction | null {
    if (!Number.isInteger(shares) || shares <= 0) return null;
    const spent = this.pendingSpent(pool);
    const anchor = this.select(unspentTxOuts, COIN, 1, spent); // authenticate + identify sender
    if (anchor === null) {
      console.log('cannot remove liquidity: need at least one COIN output to authorise');
      return null;
    }
    // The anchor COIN is returned in full; the withdrawn COIN + TOKEN are
    // appended by the protocol.
    const txOuts = [new TxOut(this.getAddress(), anchor.gathered, COIN)];
    return this.assemble(anchor.inputs, txOuts, 'removeLiquidity', { shares });
  }

  // ----- god mode: mint new TOKEN (bounded by the fixed cap) -----

  createIssue(
    amount: number,
    unspentTxOuts: readonly UnspentTxOut[],
    pool: TransactionPool,
  ): Transaction | null {
    if (!Number.isInteger(amount) || amount <= 0) return null;
    const me = this.getAddress();
    const spent = this.pendingSpent(pool);
    const anchor = this.select(unspentTxOuts, COIN, 1, spent);
    if (anchor === null) {
      console.log('cannot issue: need at least one COIN output to authorise');
      return null;
    }
    const txOuts = [
      new TxOut(me, anchor.gathered, COIN), // anchor returned untouched
      new TxOut(me, amount, TOKEN), // the mint
    ];
    return this.assemble(anchor.inputs, txOuts, 'issue', {});
  }
}
