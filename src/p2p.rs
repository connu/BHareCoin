//! Websocket gossip: sync blocks + mempool with explicitly added peers.
//!
//! The gossip protocol: five message types are all nodes ever say to each
//! other, JSON-encoded exactly like the TypeScript original. Listens on
//! localhost only; outbound connections happen ONLY when explicitly requested
//! (env var or REST call) — a node never discovers or dials peers on its own.

use std::sync::{Arc, Mutex};

use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tokio_tungstenite::{accept_async, connect_async, MaybeTlsStream, WebSocketStream};

use crate::block::Block;
use crate::node::{Node, SharedNode};
use crate::transaction::Transaction;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(tag = "type", content = "data")]
pub enum P2pMessage {
    #[serde(rename = "QUERY_LATEST")]
    QueryLatest,
    #[serde(rename = "QUERY_ALL")]
    QueryAll,
    #[serde(rename = "RESPONSE_BLOCKCHAIN")]
    ResponseBlockchain(Vec<Block>),
    #[serde(rename = "QUERY_POOL")]
    QueryPool,
    #[serde(rename = "RESPONSE_POOL")]
    ResponsePool(Vec<Transaction>),
}

fn encode(message: &P2pMessage) -> WsMessage {
    WsMessage::text(serde_json::to_string(message).expect("messages serialize"))
}

struct Peer {
    label: String,
    sender: mpsc::UnboundedSender<WsMessage>,
}

/// The peer table. Shared via Arc between the accept loop, connections, HTTP.
#[derive(Default)]
pub struct P2pServer {
    peers: Mutex<Vec<Peer>>,
}

impl P2pServer {
    fn peers(&self) -> std::sync::MutexGuard<'_, Vec<Peer>> {
        self.peers.lock().expect("peer table lock is never poisoned")
    }

    pub fn peer_labels(&self) -> Vec<String> {
        self.peers().iter().map(|p| p.label.clone()).collect()
    }

    fn broadcast(&self, message: &P2pMessage) {
        let raw = encode(message);
        for peer in self.peers().iter() {
            let _ = peer.sender.send(raw.clone());
        }
    }
}

pub fn broadcast_latest(p2p: &P2pServer, node: &SharedNode) {
    let latest = node.lock().expect("node lock").blockchain.latest_block().clone();
    p2p.broadcast(&P2pMessage::ResponseBlockchain(vec![latest]));
}

pub fn broadcast_pool(p2p: &P2pServer, node: &SharedNode) {
    let pool = node.lock().expect("node lock").mempool.transactions().to_vec();
    p2p.broadcast(&P2pMessage::ResponsePool(pool));
}

/// Listens on localhost only: no one outside this machine can connect.
pub async fn start_server(port: u16, node: SharedNode, p2p: Arc<P2pServer>) {
    let listener = TcpListener::bind(("127.0.0.1", port))
        .await
        .unwrap_or_else(|e| panic!("p2p: cannot listen on 127.0.0.1:{port}: {e}"));
    println!("p2p:  listening on ws://127.0.0.1:{port}");
    loop {
        let Ok((stream, addr)) = listener.accept().await else {
            continue;
        };
        let (node, p2p) = (node.clone(), p2p.clone());
        tokio::spawn(async move {
            match accept_async(stream).await {
                Ok(ws) => run_connection(ws, format!("inbound:{addr}"), node, p2p).await,
                Err(e) => println!("p2p:  inbound handshake from {addr} failed: {e}"),
            }
        });
    }
}

pub fn connect_to_peer(peer_url: String, node: SharedNode, p2p: Arc<P2pServer>) {
    tokio::spawn(async move {
        match connect_async(&peer_url).await {
            Ok((ws, _)) => run_connection(ws, peer_url, node, p2p).await,
            Err(e) => println!("p2p:  connection to {peer_url} failed: {e}"),
        }
    });
}

/// One implementation for both stream types (plain inbound TcpStream,
/// MaybeTls outbound).
trait WsStream:
    futures_util::Stream<Item = Result<WsMessage, tokio_tungstenite::tungstenite::Error>>
    + futures_util::Sink<WsMessage>
    + Send
    + Unpin
{
}
impl WsStream for WebSocketStream<TcpStream> {}
impl WsStream for WebSocketStream<MaybeTlsStream<TcpStream>> {}

async fn run_connection(ws: impl WsStream, label: String, node: SharedNode, p2p: Arc<P2pServer>) {
    println!("p2p:  connected to peer {label}");
    let (mut sink, mut stream) = ws.split();
    let (sender, mut outbox) = mpsc::unbounded_channel::<WsMessage>();
    p2p.peers().push(Peer { label: label.clone(), sender: sender.clone() });

    // On connect, ask where the peer's chain is — sync happens from there.
    let _ = sender.send(encode(&P2pMessage::QueryLatest));
    let _ = sender.send(encode(&P2pMessage::QueryPool));

    loop {
        tokio::select! {
            outgoing = outbox.recv() => {
                let Some(message) = outgoing else { break };
                if sink.send(message).await.is_err() {
                    break;
                }
            }
            incoming = stream.next() => {
                let Some(Ok(message)) = incoming else { break };
                if let WsMessage::Text(raw) = message {
                    handle_message(&raw, &sender, &node, &p2p);
                }
            }
        }
    }
    p2p.peers().retain(|p| p.label != label);
    println!("p2p:  peer {label} disconnected");
}

fn handle_message(
    raw: &str,
    reply_to: &mpsc::UnboundedSender<WsMessage>,
    node: &SharedNode,
    p2p: &P2pServer,
) {
    let Ok(message) = serde_json::from_str::<P2pMessage>(raw) else {
        println!("p2p:  ignoring unparseable message");
        return;
    };
    let reply = |m: &P2pMessage| {
        let _ = reply_to.send(encode(m));
    };
    match message {
        P2pMessage::QueryLatest => {
            let latest = node.lock().expect("node lock").blockchain.latest_block().clone();
            reply(&P2pMessage::ResponseBlockchain(vec![latest]));
        }
        P2pMessage::QueryAll => {
            let blocks = node.lock().expect("node lock").blockchain.blocks().to_vec();
            reply(&P2pMessage::ResponseBlockchain(blocks));
        }
        P2pMessage::QueryPool => {
            let pool = node.lock().expect("node lock").mempool.transactions().to_vec();
            reply(&P2pMessage::ResponsePool(pool));
        }
        P2pMessage::ResponseBlockchain(received) => {
            handle_blockchain_response(received, &reply, node, p2p);
        }
        P2pMessage::ResponsePool(transactions) => {
            let added = {
                let mut node = node.lock().expect("node lock");
                let mut added = false;
                for tx in transactions {
                    let state = node.blockchain.state().clone();
                    if node.mempool.add_transaction(tx, &state) == Ok(true) {
                        added = true;
                    }
                }
                added
            };
            if added {
                broadcast_pool(p2p, node); // relay so the txs gossip across the network
            }
        }
    }
}

/// The heart of synchronization. A peer sent us one or more blocks:
///  - directly extends our tip → append it
///  - is ahead but we only got the tip → ask for their whole chain
///  - is a whole chain → let fork choice (cumulative difficulty) decide
fn handle_blockchain_response(
    received: Vec<Block>,
    reply: &impl Fn(&P2pMessage),
    node: &SharedNode,
    p2p: &P2pServer,
) {
    let Some(received_latest) = received.last().cloned() else {
        return;
    };
    enum Outcome {
        Nothing,
        QueryAll,
        Accepted,
    }
    let outcome = {
        let mut guard = node.lock().expect("node lock");
        let ours = guard.blockchain.latest_block();
        if received_latest.index <= ours.index {
            Outcome::Nothing // we are not behind — nothing to do
        } else if received_latest.previous_hash == ours.hash {
            let Node { blockchain, mempool, .. } = &mut *guard;
            if blockchain.add_block(received_latest, mempool).is_ok() {
                guard.persist_if_dirty();
                Outcome::Accepted
            } else {
                Outcome::Nothing
            }
        } else if received.len() == 1 {
            Outcome::QueryAll
        } else {
            let Node { blockchain, mempool, .. } = &mut *guard;
            if blockchain.replace_chain(received, mempool).is_ok() {
                guard.persist_if_dirty();
                Outcome::Accepted
            } else {
                println!("p2p:  rejecting received chain: invalid or not heavier");
                Outcome::Nothing
            }
        }
    };
    match outcome {
        Outcome::Nothing => {}
        Outcome::QueryAll => reply(&P2pMessage::QueryAll),
        Outcome::Accepted => broadcast_latest(p2p, node), // relay across the network
    }
}
