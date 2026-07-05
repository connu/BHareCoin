import { WebSocket, WebSocketServer } from 'ws';
import type { Block } from './block.ts';
import { isValidBlockStructure } from './block.ts';
import type { Blockchain } from './blockchain.ts';
import type { Transaction } from './transaction.ts';
import type { TransactionPool } from './transactionPool.ts';

// The gossip protocol: five message types are all nodes ever say to each other.
type MessageType =
  | 'QUERY_LATEST'
  | 'QUERY_ALL'
  | 'RESPONSE_BLOCKCHAIN'
  | 'QUERY_POOL'
  | 'RESPONSE_POOL';

interface Message {
  type: MessageType;
  data: unknown;
}

interface Peer {
  socket: WebSocket;
  label: string;
}

export class P2PServer {
  private readonly peers: Peer[] = [];
  private readonly blockchain: Blockchain;
  private readonly pool: TransactionPool;

  constructor(blockchain: Blockchain, pool: TransactionPool) {
    this.blockchain = blockchain;
    this.pool = pool;
  }

  // Listens on localhost only: no one outside this machine can connect.
  start(port: number): void {
    const server = new WebSocketServer({ host: '127.0.0.1', port });
    server.on('connection', (socket, request) => {
      const label = `inbound:${request.socket.remoteAddress ?? '?'}:${request.socket.remotePort ?? '?'}`;
      this.initConnection(socket, label);
    });
    console.log(`p2p:  listening on ws://127.0.0.1:${port}`);
  }

  // Outbound connections happen ONLY when explicitly requested (env var or
  // REST call) — this node never discovers or dials peers on its own.
  connectToPeer(peerUrl: string): void {
    const socket = new WebSocket(peerUrl);
    socket.on('open', () => this.initConnection(socket, peerUrl));
    socket.on('error', (error) => {
      console.log(`p2p:  connection to ${peerUrl} failed: ${error.message}`);
    });
  }

  getPeerLabels(): string[] {
    return this.peers.map((peer) => peer.label);
  }

  broadcastLatest(): void {
    this.broadcast({
      type: 'RESPONSE_BLOCKCHAIN',
      data: [this.blockchain.getLatestBlock()],
    });
  }

  broadcastPool(): void {
    this.broadcast({
      type: 'RESPONSE_POOL',
      data: this.pool.getTransactions(),
    });
  }

  private initConnection(socket: WebSocket, label: string): void {
    this.peers.push({ socket, label });
    console.log(`p2p:  connected to peer ${label}`);
    socket.on('message', (raw) => this.handleMessage(socket, String(raw)));
    const removePeer = (): void => {
      const index = this.peers.findIndex((peer) => peer.socket === socket);
      if (index !== -1) this.peers.splice(index, 1);
    };
    socket.on('close', removePeer);
    socket.on('error', removePeer);
    // On connect, ask where the peer's chain is — sync happens from there.
    this.send(socket, { type: 'QUERY_LATEST', data: null });
    this.send(socket, { type: 'QUERY_POOL', data: null });
  }

  private handleMessage(socket: WebSocket, raw: string): void {
    let message: Message;
    try {
      message = JSON.parse(raw) as Message;
    } catch {
      console.log('p2p:  ignoring unparseable message');
      return;
    }
    switch (message.type) {
      case 'QUERY_LATEST':
        this.send(socket, {
          type: 'RESPONSE_BLOCKCHAIN',
          data: [this.blockchain.getLatestBlock()],
        });
        break;
      case 'QUERY_ALL':
        this.send(socket, {
          type: 'RESPONSE_BLOCKCHAIN',
          data: this.blockchain.getBlocks(),
        });
        break;
      case 'RESPONSE_BLOCKCHAIN':
        this.handleBlockchainResponse(socket, message.data);
        break;
      case 'QUERY_POOL':
        this.send(socket, {
          type: 'RESPONSE_POOL',
          data: this.pool.getTransactions(),
        });
        break;
      case 'RESPONSE_POOL':
        this.handlePoolResponse(message.data);
        break;
      default:
        console.log('p2p:  ignoring unknown message type');
    }
  }

  // The heart of synchronization. A peer sent us one or more blocks:
  //  - directly extends our tip → append it
  //  - is ahead but we only got the tip → ask for their whole chain
  //  - is a whole chain → let fork choice (cumulative difficulty) decide
  private handleBlockchainResponse(socket: WebSocket, data: unknown): void {
    if (!Array.isArray(data) || data.length === 0) {
      return;
    }
    const receivedChain = data as Block[];
    const receivedLatest = receivedChain.at(-1);
    if (receivedLatest === undefined || !isValidBlockStructure(receivedLatest)) {
      console.log('p2p:  received block with invalid structure');
      return;
    }
    const ourLatest = this.blockchain.getLatestBlock();
    if (receivedLatest.index <= ourLatest.index) {
      return; // we are not behind — nothing to do
    }
    if (receivedLatest.previousHash === ourLatest.hash) {
      if (this.blockchain.addBlock(receivedLatest)) {
        this.broadcastLatest(); // relay so the block gossips across the network
      }
    } else if (receivedChain.length === 1) {
      this.send(socket, { type: 'QUERY_ALL', data: null });
    } else if (this.blockchain.replaceChain(receivedChain)) {
      this.broadcastLatest();
    }
  }

  private handlePoolResponse(data: unknown): void {
    if (!Array.isArray(data)) {
      return;
    }
    let added = false;
    for (const transaction of data as Transaction[]) {
      if (
        this.pool.addTransaction(transaction, this.blockchain.getUnspentTxOuts())
      ) {
        added = true;
      }
    }
    if (added) {
      this.broadcastPool();
    }
  }

  private send(socket: WebSocket, message: Message): void {
    socket.send(JSON.stringify(message));
  }

  private broadcast(message: Message): void {
    for (const peer of this.peers) {
      if (peer.socket.readyState === WebSocket.OPEN) {
        this.send(peer.socket, message);
      }
    }
  }
}
