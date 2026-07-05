import { Blockchain } from './blockchain.ts';
import type { MintController } from './http.ts';
import { startHttpServer } from './http.ts';
import { P2PServer } from './p2p.ts';
import { TransactionPool } from './transactionPool.ts';
import { Wallet } from './wallet.ts';

const httpPort = Number(process.env.HTTP_PORT ?? 3001);
const p2pPort = Number(process.env.P2P_PORT ?? 6001);
const walletFile = process.env.WALLET_FILE ?? `wallets/wallet-${httpPort}.key`;
const initialPeers = (process.env.PEERS ?? '').split(',').filter(Boolean);
const mintOnStart = process.env.MINT === '1';

const pool = new TransactionPool();
const blockchain = new Blockchain(pool);
const wallet = new Wallet(walletFile);
const p2p = new P2PServer(blockchain, pool);

// The minting loop: one Proof-of-Stake lottery attempt per second. Each new
// second is a new ticket; winning probability scales with our balance.
let minting = mintOnStart;
const minter: MintController = {
  isMinting: () => minting,
  start: () => {
    minting = true;
    console.log('mint: minting started');
  },
  stop: () => {
    minting = false;
    console.log('mint: minting stopped');
  },
};

setInterval(() => {
  if (!minting) return;
  const block = blockchain.attemptToMintBlock(wallet);
  if (block !== null) {
    console.log(
      `mint: minted block ${block.index} ` +
        `(difficulty ${block.difficulty}, ${block.data.length} tx)`,
    );
    p2p.broadcastLatest();
  }
}, 1000);

p2p.start(p2pPort);
startHttpServer(httpPort, blockchain, pool, wallet, p2p, minter);
for (const peer of initialPeers) {
  p2p.connectToPeer(peer);
}

console.log(`node: wallet address ${wallet.getAddress()}`);
console.log(`node: minting ${minting ? 'ON' : 'OFF'} — UI at http://127.0.0.1:${httpPort}`);
