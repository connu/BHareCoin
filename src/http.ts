import { readFileSync } from 'node:fs';
import { createServer } from 'node:http';
import type { IncomingMessage, ServerResponse } from 'node:http';
import { getSpotPrice } from './amm.ts';
import type { Blockchain } from './blockchain.ts';
import {
  getEconomicHistory,
  getEconomicSnapshot,
  getLorenz,
  getMarketHistory,
  getRichList,
} from './economics.ts';
import { getTokenSupply } from './ledger.ts';
import type { P2PServer } from './p2p.ts';
import type { EconomySimulator } from './simulator.ts';
import { COIN, getBalance, TOKEN } from './transaction.ts';
import type { Transaction } from './transaction.ts';
import type { TransactionPool } from './transactionPool.ts';
import type { Wallet } from './wallet.ts';

// Lets the REST layer start/stop the minting loop that lives in main.ts.
export interface MintController {
  isMinting(): boolean;
  start(): void;
  stop(): void;
}

export interface HttpDeps {
  blockchain: Blockchain;
  pool: TransactionPool;
  wallet: Wallet;
  p2p: P2PServer;
  minter: MintController;
  simulator: EconomySimulator;
}

const json = (res: ServerResponse, status: number, body: unknown): void => {
  res.writeHead(status, { 'content-type': 'application/json' });
  res.end(JSON.stringify(body, null, 2));
};

const readJsonBody = (req: IncomingMessage): Promise<Record<string, unknown>> =>
  new Promise((resolve) => {
    let body = '';
    req.on('data', (chunk: Buffer) => {
      body += chunk.toString();
    });
    req.on('end', () => {
      try {
        resolve(JSON.parse(body) as Record<string, unknown>);
      } catch {
        resolve({});
      }
    });
  });

export const startHttpServer = (port: number, deps: HttpDeps): void => {
  const { blockchain, pool, wallet, p2p, minter, simulator } = deps;

  const handle = async (
    req: IncomingMessage,
    res: ServerResponse,
  ): Promise<void> => {
    const url = new URL(req.url ?? '/', 'http://127.0.0.1');
    const [seg1, seg2] = url.pathname.split('/').filter(Boolean);
    const method = req.method ?? 'GET';

    // --- explorer + wallet UI ---
    if (method === 'GET' && seg1 === undefined) {
      const html = readFileSync(
        new URL('../public/index.html', import.meta.url),
        'utf8',
      );
      res.writeHead(200, { 'content-type': 'text/html' });
      res.end(html);
      return;
    }

    // --- chain ---
    if (method === 'GET' && seg1 === 'blocks' && seg2 === undefined) {
      json(res, 200, blockchain.getBlocks());
      return;
    }
    if (method === 'GET' && seg1 === 'block' && seg2 !== undefined) {
      const block = blockchain.getBlocks().find((b) => b.hash === seg2);
      json(res, block ? 200 : 404, block ?? { error: 'block not found' });
      return;
    }
    if (method === 'GET' && seg1 === 'utxos') {
      json(res, 200, blockchain.getUnspentTxOuts());
      return;
    }

    // --- economics & analytics ---
    if (method === 'GET' && seg1 === 'economics') {
      json(
        res,
        200,
        getEconomicSnapshot(
          blockchain.getBlocks(),
          blockchain.getUnspentTxOuts(),
          blockchain.getPool().reserveCoin,
        ),
      );
      return;
    }
    if (method === 'GET' && seg1 === 'history') {
      json(res, 200, getEconomicHistory(blockchain.getBlocks()));
      return;
    }
    if (method === 'GET' && seg1 === 'richlist') {
      json(
        res,
        200,
        getRichList(blockchain.getUnspentTxOuts(), simulator.getLabels()),
      );
      return;
    }
    if (method === 'GET' && seg1 === 'lorenz') {
      json(res, 200, getLorenz(blockchain.getUnspentTxOuts()));
      return;
    }

    // --- market (AMM DEX) ---
    if (method === 'GET' && seg1 === 'market' && seg2 === undefined) {
      const poolState = blockchain.getPool();
      const utxos = blockchain.getUnspentTxOuts();
      json(res, 200, {
        price: getSpotPrice(poolState),
        referencePrice: simulator.getReferencePrice(),
        reserveCoin: poolState.reserveCoin,
        reserveToken: poolState.reserveToken,
        totalShares: poolState.totalShares,
        tokenSupply: getTokenSupply(blockchain.getLedgerState()),
        myShares: blockchain.getLpShares().get(wallet.getAddress()) ?? 0,
        myCoin: wallet.getBalance(utxos, COIN),
        myToken: wallet.getBalance(utxos, TOKEN),
      });
      return;
    }
    if (method === 'GET' && seg1 === 'market' && seg2 === 'history') {
      json(res, 200, getMarketHistory(blockchain.getBlocks()));
      return;
    }

    const submit = (transaction: Transaction | null, failMsg: string): void => {
      if (
        transaction === null ||
        !pool.addTransaction(transaction, blockchain.getLedgerState())
      ) {
        json(res, 400, { error: failMsg });
        return;
      }
      p2p.broadcastPool();
      json(res, 201, transaction);
    };

    if (method === 'POST' && seg1 === 'swap') {
      const body = await readJsonBody(req);
      const { assetIn, amountIn } = body;
      if ((assetIn !== COIN && assetIn !== TOKEN) || typeof amountIn !== 'number') {
        json(res, 400, { error: 'body must be {assetIn: "COIN"|"TOKEN", amountIn: number}' });
        return;
      }
      submit(
        wallet.createSwap(assetIn, amountIn, blockchain.getUnspentTxOuts(), pool, blockchain.getPool()),
        'swap failed (no liquidity, insufficient balance, or amount too small)',
      );
      return;
    }
    if (method === 'POST' && seg1 === 'liquidity') {
      const body = await readJsonBody(req);
      const action = body.action;
      if (action === 'add') {
        const { amountToken, initialCoin } = body;
        if (typeof amountToken !== 'number') {
          json(res, 400, { error: 'body must be {action:"add", amountToken:number, initialCoin?:number}' });
          return;
        }
        submit(
          wallet.createAddLiquidity(
            amountToken, blockchain.getUnspentTxOuts(), pool, blockchain.getPool(),
            typeof initialCoin === 'number' ? initialCoin : undefined,
          ),
          'add liquidity failed (insufficient balance or wrong ratio)',
        );
        return;
      }
      if (action === 'remove') {
        const { shares } = body;
        if (typeof shares !== 'number') {
          json(res, 400, { error: 'body must be {action:"remove", shares:number}' });
          return;
        }
        submit(
          wallet.createRemoveLiquidity(shares, blockchain.getUnspentTxOuts(), pool),
          'remove liquidity failed (not enough shares or no COIN to authorise)',
        );
        return;
      }
      json(res, 400, { error: 'action must be "add" or "remove"' });
      return;
    }
    if (method === 'POST' && seg1 === 'token' && seg2 === 'issue') {
      const body = await readJsonBody(req);
      const { amount } = body;
      if (typeof amount !== 'number') {
        json(res, 400, { error: 'body must be {amount: number}' });
        return;
      }
      submit(
        wallet.createIssue(amount, blockchain.getUnspentTxOuts(), pool),
        'issue failed (exceeds token cap or no COIN to authorise)',
      );
      return;
    }

    // --- wallet ---
    if (method === 'GET' && seg1 === 'address') {
      json(res, 200, { address: wallet.getAddress() });
      return;
    }
    if (method === 'GET' && seg1 === 'balance' && seg2 === undefined) {
      json(res, 200, {
        address: wallet.getAddress(),
        balance: wallet.getBalance(blockchain.getUnspentTxOuts()),
      });
      return;
    }
    if (method === 'GET' && seg1 === 'balance' && seg2 !== undefined) {
      json(res, 200, {
        address: seg2,
        balance: getBalance(seg2, blockchain.getUnspentTxOuts()),
      });
      return;
    }

    // --- transactions ---
    if (method === 'GET' && seg1 === 'pool') {
      json(res, 200, pool.getTransactions());
      return;
    }
    if (method === 'POST' && seg1 === 'transactions') {
      const body = await readJsonBody(req);
      const { address, amount, fee } = body;
      if (typeof address !== 'string' || typeof amount !== 'number') {
        json(res, 400, { error: 'body must be {address: string, amount: number, fee?: number}' });
        return;
      }
      const transaction = wallet.createTransaction(
        address,
        amount,
        blockchain.getUnspentTxOuts(),
        pool,
        typeof fee === 'number' ? fee : 0,
      );
      if (
        transaction === null ||
        !pool.addTransaction(transaction, blockchain.getLedgerState())
      ) {
        json(res, 400, { error: 'could not create transaction (bad address/amount or insufficient balance)' });
        return;
      }
      p2p.broadcastPool();
      json(res, 201, transaction);
      return;
    }

    // --- god mode: faucet (synthetic world only) ---
    // The Treasury (this node's mined balance) distributes coins to any address.
    if (method === 'POST' && seg1 === 'faucet') {
      const body = await readJsonBody(req);
      const { address, amount } = body;
      if (typeof address !== 'string' || typeof amount !== 'number') {
        json(res, 400, { error: 'body must be {address: string, amount: number}' });
        return;
      }
      const transaction = wallet.createTransaction(
        address,
        amount,
        blockchain.getUnspentTxOuts(),
        pool,
      );
      if (
        transaction === null ||
        !pool.addTransaction(transaction, blockchain.getLedgerState())
      ) {
        json(res, 400, {
          error: 'faucet failed — treasury balance too low (mint some blocks first)',
        });
        return;
      }
      p2p.broadcastPool();
      json(res, 201, transaction);
      return;
    }

    // --- economy simulator ---
    if (method === 'GET' && seg1 === 'sim') {
      json(res, 200, {
        running: simulator.isRunning(),
        intensity: simulator.getIntensity(),
        seeded: simulator.hasSeeded(),
        actors: simulator.getSummaries(),
      });
      return;
    }
    if (method === 'POST' && seg1 === 'sim' && seg2 === 'start') {
      simulator.start();
      json(res, 200, { running: true });
      return;
    }
    if (method === 'POST' && seg1 === 'sim' && seg2 === 'stop') {
      simulator.stop();
      json(res, 200, { running: false });
      return;
    }
    if (method === 'POST' && seg1 === 'sim' && seg2 === 'seed') {
      const funded = simulator.seed();
      p2p.broadcastPool();
      json(res, funded > 0 ? 200 : 400, {
        funded,
        error: funded > 0 ? undefined : 'treasury too poor — mint blocks first',
      });
      return;
    }
    if (method === 'POST' && seg1 === 'sim' && seg2 === 'intensity') {
      const body = await readJsonBody(req);
      const { intensity } = body;
      if (typeof intensity !== 'number') {
        json(res, 400, { error: 'body must be {intensity: number}' });
        return;
      }
      simulator.setIntensity(intensity);
      json(res, 200, { intensity: simulator.getIntensity() });
      return;
    }

    // --- minting ---
    if (method === 'GET' && seg1 === 'minter') {
      json(res, 200, { minting: minter.isMinting(), address: wallet.getAddress() });
      return;
    }
    if (method === 'POST' && seg1 === 'minter' && seg2 === 'start') {
      minter.start();
      json(res, 200, { minting: true });
      return;
    }
    if (method === 'POST' && seg1 === 'minter' && seg2 === 'stop') {
      minter.stop();
      json(res, 200, { minting: false });
      return;
    }

    // --- peers ---
    if (method === 'GET' && seg1 === 'peers') {
      json(res, 200, p2p.getPeerLabels());
      return;
    }
    if (method === 'POST' && seg1 === 'peers') {
      const body = await readJsonBody(req);
      const { peer } = body;
      if (typeof peer !== 'string' || !peer.startsWith('ws://')) {
        json(res, 400, { error: 'body must be {peer: "ws://host:port"}' });
        return;
      }
      p2p.connectToPeer(peer);
      json(res, 200, { connectingTo: peer });
      return;
    }

    json(res, 404, { error: 'not found' });
  };

  const server = createServer((req, res) => {
    handle(req, res).catch((error: unknown) => {
      json(res, 500, { error: String(error) });
    });
  });
  // localhost only — the API (and the wallet it controls) is not reachable
  // from other machines.
  server.listen(port, '127.0.0.1', () => {
    console.log(`http: listening on http://127.0.0.1:${port}`);
  });
};
