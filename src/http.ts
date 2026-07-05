import { readFileSync } from 'node:fs';
import { createServer } from 'node:http';
import type { IncomingMessage, ServerResponse } from 'node:http';
import type { Blockchain } from './blockchain.ts';
import type { P2PServer } from './p2p.ts';
import { getBalance } from './transaction.ts';
import type { TransactionPool } from './transactionPool.ts';
import type { Wallet } from './wallet.ts';

// Lets the REST layer start/stop the minting loop that lives in main.ts.
export interface MintController {
  isMinting(): boolean;
  start(): void;
  stop(): void;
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

export const startHttpServer = (
  port: number,
  blockchain: Blockchain,
  pool: TransactionPool,
  wallet: Wallet,
  p2p: P2PServer,
  minter: MintController,
): void => {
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
        !pool.addTransaction(transaction, blockchain.getUnspentTxOuts())
      ) {
        json(res, 400, { error: 'could not create transaction (bad address/amount or insufficient balance)' });
        return;
      }
      p2p.broadcastPool();
      json(res, 201, transaction);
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
