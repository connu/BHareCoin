import { Blockchain } from './blockchain.ts';
import type { MintController } from './http.ts';
import { startHttpServer } from './http.ts';
import { P2PServer } from './p2p.ts';
import { EconomySimulator } from './simulator.ts';
import { loadChain, saveChain } from './storage.ts';
import { TransactionPool } from './transactionPool.ts';
import { Wallet } from './wallet.ts';

const httpPort = Number(process.env.HTTP_PORT ?? 3001);
const p2pPort = Number(process.env.P2P_PORT ?? 6001);
const walletFile = process.env.WALLET_FILE ?? `wallets/wallet-${httpPort}.key`;
const simKeyDir = process.env.SIM_DIR ?? `wallets/sim-${httpPort}`;
const chainFile = process.env.CHAIN_FILE ?? `data/chain-${httpPort}.json`;
const initialPeers = (process.env.PEERS ?? '').split(',').filter(Boolean);
const mintOnStart = process.env.MINT === '1';
// SIM=1 boots the full economy demo: minting on, then auto-seed + simulate
// once the treasury is rich enough. Great for a one-command portfolio demo.
const simOnStart = process.env.SIM === '1';
// PERSIST=0 disables saving/loading the chain to disk (defaults to on).
const persist = process.env.PERSIST !== '0';

const pool = new TransactionPool();
const blockchain = new Blockchain(pool);
const wallet = new Wallet(walletFile);
const p2p = new P2PServer(blockchain, pool);
const simulator = new EconomySimulator(blockchain, pool, wallet, p2p, simKeyDir);

// Restore a persisted chain (fully re-validated on load), then start saving.
if (persist) {
  const saved = loadChain(chainFile);
  if (saved !== null && blockchain.adoptChain(saved)) {
    console.log(`node: restored chain from ${chainFile} (height ${blockchain.getBlocks().length - 1})`);
  }
  blockchain.setOnCommit((blocks) => saveChain(chainFile, blocks));
}

// The minting loop: one Proof-of-Stake lottery attempt per second. Each new
// second is a new ticket; winning probability scales with our balance.
let minting = mintOnStart || simOnStart;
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

// If a restored chain already has a funded economy, don't seed it again; just
// resume simulating.
let autoSeeded = simulator.getSummaries().some((a) => a.balance > 0);
if (autoSeeded && simOnStart) simulator.start();

setInterval(() => {
  if (minting) {
    const block = blockchain.attemptToMintBlock(wallet);
    if (block !== null) {
      console.log(
        `mint: minted block ${block.index} ` +
          `(difficulty ${block.difficulty}, ${block.data.length} tx)`,
      );
      p2p.broadcastLatest();
    }
  }

  // In SIM mode, once the treasury has enough coins, seed the economy once and
  // start the simulator automatically.
  if (simOnStart && !autoSeeded) {
    if (wallet.getBalance(blockchain.getUnspentTxOuts()) > 400) {
      if (simulator.seed() > 0) {
        autoSeeded = true;
        simulator.start();
      }
    }
  }

  simulator.tick();
}, 1000);

p2p.start(p2pPort);
startHttpServer(httpPort, { blockchain, pool, wallet, p2p, minter, simulator });
for (const peer of initialPeers) {
  p2p.connectToPeer(peer);
}

console.log(`node: wallet address ${wallet.getAddress()}`);
console.log(`node: minting ${minting ? 'ON' : 'OFF'} — UI at http://127.0.0.1:${httpPort}`);
if (simOnStart) {
  console.log('node: SIM mode — economy will self-seed once the treasury is funded');
}
