// The agent-based economy simulator — the payoff of a synthetic world. A real
// blockchain waits for real humans to transact; here we populate the economy
// with autonomous actors of different wealth and behaviour, so the analytics
// (velocity, fee markets, wealth inequality) have a living economy to measure.
//
// Every actor is a real wallet with a real keypair signing real transactions
// against the real ledger — nothing here bypasses consensus. We just have a
// god's-eye ability to CREATE participants and fund them, which no production
// chain can (or should) do.

import { getSpotPrice } from './amm.ts';
import type { Blockchain } from './blockchain.ts';
import { getTokenSupply } from './ledger.ts';
import type { P2PServer } from './p2p.ts';
import { COIN, TOKEN } from './transaction.ts';
import type { Transaction, UnspentTxOut } from './transaction.ts';
import type { Pool } from './amm.ts';
import type { TransactionPool } from './transactionPool.ts';
import { Wallet } from './wallet.ts';

// Market bootstrap sizing (COIN/TOKEN). Deliberately small so the pool forms
// within a minute or two of minting.
const INITIAL_TOKEN_ISSUE = 200000;
const INITIAL_POOL_COIN = 800;
const INITIAL_POOL_TOKEN = 800; // 1:1 → initial price of 1.0 COIN per TOKEN
const ACTOR_TOKEN_GRANT = 200;

interface ActorProfile {
  name: string;
  // Relative share of the treasury's seed funding — the source of the economy's
  // initial inequality (a whale starts with far more than a retail actor).
  weight: number;
  // Rough probability this actor initiates a transfer on a given tick.
  activity: number;
}

const PROFILES: ActorProfile[] = [
  { name: 'Whale', weight: 40, activity: 0.2 },
  { name: 'Exchange', weight: 25, activity: 0.9 },
  { name: 'Merchant', weight: 8, activity: 0.7 },
  { name: 'Fund', weight: 15, activity: 0.4 },
  { name: 'Alice', weight: 3, activity: 0.6 },
  { name: 'Bob', weight: 3, activity: 0.6 },
  { name: 'Carol', weight: 2, activity: 0.5 },
  { name: 'Dave', weight: 2, activity: 0.5 },
  { name: 'Erin', weight: 1, activity: 0.4 },
  { name: 'Frank', weight: 1, activity: 0.4 },
];

export interface Actor {
  name: string;
  wallet: Wallet;
}

export interface ActorSummary {
  name: string;
  address: string;
  balance: number;
}

const randomInt = (min: number, max: number): number =>
  Math.floor(Math.random() * (max - min + 1)) + min;

export class EconomySimulator {
  readonly actors: Actor[];
  private running = false;
  private intensity = 3; // action attempts per tick
  private seeded = false;
  private tokenDistributed = false;
  // A slowly drifting "fair value" the arbitrageurs trade the pool price toward.
  private referencePrice = 1.0;
  private readonly blockchain: Blockchain;
  private readonly pool: TransactionPool;
  private readonly treasury: Wallet;
  private readonly p2p: P2PServer;

  constructor(
    blockchain: Blockchain,
    pool: TransactionPool,
    treasury: Wallet,
    p2p: P2PServer,
    keyDir = 'wallets/sim',
  ) {
    this.blockchain = blockchain;
    this.pool = pool;
    this.treasury = treasury;
    this.p2p = p2p;
    this.actors = PROFILES.map((profile) => ({
      name: profile.name,
      wallet: new Wallet(`${keyDir}/${profile.name.toLowerCase()}.key`),
    }));
  }

  isRunning(): boolean {
    return this.running;
  }

  getIntensity(): number {
    return this.intensity;
  }

  setIntensity(value: number): void {
    this.intensity = Math.max(1, Math.min(20, Math.floor(value)));
  }

  start(): void {
    this.running = true;
    console.log('sim:  economy simulator started');
  }

  stop(): void {
    this.running = false;
    console.log('sim:  economy simulator stopped');
  }

  // Address → label map so the analytics can name the actors (and treasury).
  getLabels(): Map<string, string> {
    const labels = new Map<string, string>();
    labels.set(this.treasury.getAddress(), 'Treasury');
    for (const actor of this.actors) {
      labels.set(actor.wallet.getAddress(), actor.name);
    }
    return labels;
  }

  getSummaries(): ActorSummary[] {
    const utxos = this.blockchain.getUnspentTxOuts();
    return this.actors.map((actor) => ({
      name: actor.name,
      address: actor.wallet.getAddress(),
      balance: actor.wallet.getBalance(utxos),
    }));
  }

  // Distribute treasury funds to actors by profile weight — the "big bang" that
  // creates the starting wealth distribution. Requires the treasury to have
  // mined enough first. Returns how many actors were funded.
  seed(perWeightUnit = 20): number {
    const treasuryBalance = this.treasury.getBalance(
      this.blockchain.getUnspentTxOuts(),
    );
    const totalWeight = PROFILES.reduce((sum, p) => sum + p.weight, 0);
    const budget = Math.min(
      treasuryBalance - 10,
      totalWeight * perWeightUnit,
    );
    if (budget <= totalWeight) {
      console.log('sim:  treasury too poor to seed — mint some blocks first');
      return 0;
    }
    let funded = 0;
    for (let i = 0; i < PROFILES.length; i++) {
      const profile = PROFILES[i];
      const actor = this.actors[i];
      if (!profile || !actor) continue;
      const amount = Math.floor((profile.weight / totalWeight) * budget);
      if (amount <= 0) continue;
      const tx = this.treasury.createTransaction(
        actor.wallet.getAddress(),
        amount,
        this.blockchain.getUnspentTxOuts(),
        this.pool,
      );
      if (
        tx !== null &&
        this.pool.addTransaction(tx, this.blockchain.getLedgerState())
      ) {
        funded++;
      }
    }
    if (funded > 0) {
      this.seeded = true;
      this.p2p.broadcastPool();
      console.log(`sim:  seeded ${funded} actors from treasury`);
    }
    return funded;
  }

  hasSeeded(): boolean {
    return this.seeded;
  }

  // The "fair value" the arbitrageurs push the pool price toward — exposed for
  // the dashboard so you can see the pool price chase it.
  getReferencePrice(): number {
    return this.referencePrice;
  }

  // Bring the market to life in phases as the treasury accrues funds: mint the
  // token, seed the liquidity pool, then hand each trader some inventory. One
  // action per tick, each gated on the current on-chain state so block timing
  // never breaks it. Returns true if it acted (consuming the tick).
  private bootstrapMarket(): boolean {
    const state = this.blockchain.getLedgerState();
    const utxos = state.unspentTxOuts;
    const pool = this.blockchain.getPool();
    const treasuryCoin = this.treasury.getBalance(utxos, COIN);
    const treasuryToken = this.treasury.getBalance(utxos, TOKEN);

    if (getTokenSupply(state) === 0) {
      if (treasuryCoin < INITIAL_POOL_COIN + 200) return false;
      const tx = this.treasury.createIssue(INITIAL_TOKEN_ISSUE, utxos, this.pool);
      if (tx && this.pool.addTransaction(tx, state)) {
        console.log('sim:  issued initial TOKEN supply');
        this.p2p.broadcastPool();
      }
      return true;
    }
    if (pool.totalShares === 0) {
      if (treasuryToken < INITIAL_POOL_TOKEN || treasuryCoin < INITIAL_POOL_COIN) return false;
      const tx = this.treasury.createAddLiquidity(
        INITIAL_POOL_TOKEN, utxos, this.pool, pool, INITIAL_POOL_COIN,
      );
      if (tx && this.pool.addTransaction(tx, state)) {
        console.log('sim:  seeded the AMM liquidity pool');
        this.p2p.broadcastPool();
      }
      return true;
    }
    if (!this.tokenDistributed) {
      const target = this.actors.find(
        (a) => a.wallet.getBalance(utxos, TOKEN) === 0,
      );
      if (target === undefined) {
        this.tokenDistributed = true;
        return false;
      }
      if (treasuryToken < ACTOR_TOKEN_GRANT) return false;
      const tx = this.treasury.createTransaction(
        target.wallet.getAddress(), ACTOR_TOKEN_GRANT, utxos, this.pool, 0, TOKEN,
      );
      if (tx && this.pool.addTransaction(tx, state)) this.p2p.broadcastPool();
      return true;
    }
    return false;
  }

  // One simulation step: bootstrap the market if it isn't ready, otherwise a
  // mix of pool trades (arbitrage toward the drifting reference) and plain
  // transfers. Returns the number of transactions submitted.
  tick(): number {
    if (!this.running || this.actors.length < 2) return 0;
    if (this.bootstrapMarket()) return 0;

    // Bounded random walk of the reference price the arbitrageurs chase.
    this.referencePrice = Math.min(
      4, Math.max(0.25, this.referencePrice * (1 + (Math.random() - 0.5) * 0.05)),
    );

    const utxos = this.blockchain.getUnspentTxOuts();
    const pool = this.blockchain.getPool();
    let submitted = 0;

    for (let attempt = 0; attempt < this.intensity; attempt++) {
      const actor = this.actors[randomInt(0, this.actors.length - 1)];
      if (!actor) continue;
      const profile = PROFILES.find((p) => p.name === actor.name);
      if (profile && Math.random() > profile.activity) continue;

      const tx =
        Math.random() < 0.55
          ? this.buildTrade(actor, utxos, pool)
          : this.buildTransfer(actor, utxos);
      if (tx !== null && this.pool.addTransaction(tx, this.blockchain.getLedgerState())) {
        submitted++;
      }
    }

    if (submitted > 0) this.p2p.broadcastPool();
    return submitted;
  }

  private buildTransfer(actor: Actor, utxos: readonly UnspentTxOut[]): Transaction | null {
    const balance = actor.wallet.getBalance(utxos, COIN);
    if (balance < 5) return null;
    let receiver = actor;
    while (receiver === actor) {
      const pick = this.actors[randomInt(0, this.actors.length - 1)];
      if (pick) receiver = pick;
    }
    const amount = Math.max(1, Math.floor((balance * randomInt(1, 15)) / 100));
    const fee = randomInt(1, 3);
    return actor.wallet.createTransaction(
      receiver.wallet.getAddress(), amount, utxos, this.pool, fee, COIN,
    );
  }

  // Arbitrage logic: if the pool price is below fair value, TOKEN is cheap so
  // buy it (pushing the price up); if above, sell (pushing it down). Near fair
  // value, trade randomly (noise). This is what keeps the pool price honest.
  private buildTrade(
    actor: Actor,
    utxos: readonly UnspentTxOut[],
    pool: Pool,
  ): Transaction | null {
    if (pool.totalShares === 0) return this.buildTransfer(actor, utxos);
    const spot = getSpotPrice(pool);
    const coin = actor.wallet.getBalance(utxos, COIN);
    const token = actor.wallet.getBalance(utxos, TOKEN);
    let buyToken: boolean;
    if (spot < this.referencePrice * 0.99) buyToken = true;
    else if (spot > this.referencePrice * 1.01) buyToken = false;
    else buyToken = Math.random() < 0.5;

    if (buyToken) {
      if (coin < 5) return null;
      const amountIn = Math.max(1, Math.floor((coin * randomInt(2, 12)) / 100));
      return actor.wallet.createSwap(COIN, amountIn, utxos, this.pool, pool);
    }
    if (token < 5) return null;
    const amountIn = Math.max(1, Math.floor((token * randomInt(2, 12)) / 100));
    return actor.wallet.createSwap(TOKEN, amountIn, utxos, this.pool, pool);
  }
}
