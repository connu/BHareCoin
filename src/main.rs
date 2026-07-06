//! Wiring: config from env vars, persistence, the minting + simulator loop,
//! p2p, and the HTTP server.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rustchain::blockchain::Blockchain;
use rustchain::http::{self, AppState};
use rustchain::mempool::Mempool;
use rustchain::node::{Node, SharedNode};
use rustchain::p2p::{self, broadcast_latest, broadcast_pool, connect_to_peer, P2pServer};
use rustchain::simulator::EconomySimulator;
use rustchain::storage::load_chain;
use rustchain::transaction::Asset;
use rustchain::wallet::Wallet;

fn env_or(name: &str, default: String) -> String {
    std::env::var(name).ok().filter(|v| !v.is_empty()).unwrap_or(default)
}

#[tokio::main]
async fn main() {
    let http_port: u16 = env_or("HTTP_PORT", "3001".into()).parse().expect("HTTP_PORT is a port");
    let p2p_port: u16 = env_or("P2P_PORT", "6001".into()).parse().expect("P2P_PORT is a port");
    let wallet_file = PathBuf::from(env_or("WALLET_FILE", format!("wallets/wallet-{http_port}.key")));
    let sim_key_dir = PathBuf::from(env_or("SIM_DIR", format!("wallets/sim-{http_port}")));
    let chain_file = PathBuf::from(env_or("CHAIN_FILE", format!("data/chain-{http_port}.json")));
    let initial_peers: Vec<String> = env_or("PEERS", String::new())
        .split(',')
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    let mint_on_start = std::env::var("MINT").as_deref() == Ok("1");
    // SIM=1 boots the full economy demo: minting on, then auto-seed + simulate
    // once the treasury is rich enough. Great for a one-command demo.
    let sim_on_start = std::env::var("SIM").as_deref() == Ok("1");
    // PERSIST=0 disables saving/loading the chain to disk (defaults to on).
    let persist = std::env::var("PERSIST").as_deref() != Ok("0");

    let wallet = Wallet::open(&wallet_file).expect("wallet opens");
    let simulator = EconomySimulator::new(&sim_key_dir).expect("simulator wallets open");
    let mut blockchain = Blockchain::new();
    let mut mempool = Mempool::default();

    // Restore a persisted chain (fully re-validated on load), then start saving.
    if persist {
        if let Some(saved) = load_chain(&chain_file) {
            match blockchain.adopt_chain(saved, &mut mempool) {
                Ok(()) => println!(
                    "node: restored chain from {} (height {})",
                    chain_file.display(),
                    blockchain.blocks().len() - 1
                ),
                Err(error) => println!("node: ignoring saved chain: {error}"),
            }
        }
    }

    let address = wallet.address().to_owned();
    let node: SharedNode = Arc::new(Mutex::new(Node {
        blockchain,
        mempool,
        wallet,
        simulator,
        minting: mint_on_start || sim_on_start,
        chain_file: persist.then_some(chain_file),
    }));
    let p2p = Arc::new(P2pServer::default());

    tokio::spawn(p2p::start_server(p2p_port, node.clone(), p2p.clone()));
    for peer in initial_peers {
        connect_to_peer(peer, node.clone(), p2p.clone());
    }

    // If a restored chain already has a funded economy, don't seed it again;
    // just resume simulating.
    let mut auto_seeded = {
        let mut guard = node.lock().expect("node lock");
        let seeded = guard
            .simulator
            .summaries(&guard.blockchain)
            .iter()
            .any(|a| a.balance > 0);
        if seeded && sim_on_start {
            guard.simulator.start();
        }
        seeded
    };

    // The minting loop: one Proof-of-Stake lottery attempt per second. Each
    // new second is a new ticket; winning probability scales with our balance.
    {
        let node = node.clone();
        let p2p = p2p.clone();
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(Duration::from_secs(1));
            loop {
                ticker.tick().await;
                let (minted, pool_grew) = {
                    let mut guard = node.lock().expect("node lock");
                    let Node { blockchain, mempool, simulator, wallet, minting, .. } = &mut *guard;

                    let minted = if *minting {
                        let minter_address = wallet.address().to_owned();
                        blockchain.attempt_to_mint_block(&minter_address, mempool)
                    } else {
                        None
                    };

                    // In SIM mode, once the treasury has enough coins, seed
                    // the economy once and start the simulator automatically.
                    if sim_on_start && !auto_seeded {
                        let balance =
                            wallet.balance(&blockchain.state().unspent_tx_outs, Asset::Coin);
                        if balance > 400 && simulator.seed(blockchain, mempool, wallet) > 0 {
                            auto_seeded = true;
                            simulator.start();
                        }
                    }

                    let pool_before = mempool.transactions().len();
                    simulator.tick(blockchain, mempool, wallet);
                    let pool_grew = mempool.transactions().len() > pool_before;

                    guard.persist_if_dirty();
                    (minted, pool_grew)
                };
                if let Some(block) = minted {
                    println!(
                        "mint: minted block {} (difficulty {}, {} tx)",
                        block.index,
                        block.difficulty,
                        block.data.len()
                    );
                    broadcast_latest(&p2p, &node);
                }
                if pool_grew {
                    broadcast_pool(&p2p, &node);
                }
            }
        });
    }

    println!("node: wallet address {address}");
    println!(
        "node: minting {} — UI at http://127.0.0.1:{http_port}",
        if mint_on_start || sim_on_start { "ON" } else { "OFF" }
    );
    if sim_on_start {
        println!("node: SIM mode — economy will self-seed once the treasury is funded");
    }

    http::serve(http_port, AppState { node, p2p }).await;
}
