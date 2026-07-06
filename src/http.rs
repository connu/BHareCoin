//! REST API + serves the dashboard. Localhost only — the API (and the wallet
//! it controls) is not reachable from other machines.
//!
//! Response shapes stay camelCase-compatible with the TypeScript original so
//! the dashboard needed only additive changes (the Orders tab).

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Html;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::amm::get_spot_price;
use crate::economics::{
    get_economic_history, get_economic_snapshot, get_lorenz, get_market_history, get_rich_list,
};
use crate::ledger::get_token_supply;
use crate::node::{Node, SharedNode};
use crate::orderbook::{OrderBook, PRICE_SCALE};
use crate::p2p::{broadcast_pool, connect_to_peer, P2pServer};
use crate::transaction::{get_balance, Asset, Side, Transaction};

#[derive(Clone)]
pub struct AppState {
    pub node: SharedNode,
    pub p2p: Arc<P2pServer>,
}

type ApiResult = (StatusCode, Json<Value>);

fn ok(body: Value) -> ApiResult {
    (StatusCode::OK, Json(body))
}

fn bad_request(message: impl std::fmt::Display) -> ApiResult {
    (StatusCode::BAD_REQUEST, Json(json!({ "error": message.to_string() })))
}

pub async fn serve(port: u16, state: AppState) {
    let app = Router::new()
        .route("/", get(index))
        // --- chain ---
        .route("/blocks", get(blocks))
        .route("/block/{hash}", get(block_by_hash))
        .route("/utxos", get(utxos))
        // --- economics & analytics ---
        .route("/economics", get(economics))
        .route("/history", get(history))
        .route("/richlist", get(richlist))
        .route("/lorenz", get(lorenz))
        // --- market (AMM DEX) ---
        .route("/market", get(market))
        .route("/market/history", get(market_history))
        .route("/swap", post(swap))
        .route("/liquidity", post(liquidity))
        .route("/token/issue", post(token_issue))
        // --- limit order book ---
        .route("/orderbook", get(orderbook))
        .route("/orders", post(place_order))
        .route("/orders/cancel", post(cancel_order))
        // --- wallet ---
        .route("/address", get(address))
        .route("/balance", get(my_balance))
        .route("/balance/{address}", get(balance_of))
        // --- transactions ---
        .route("/pool", get(pool))
        .route("/transactions", post(create_transaction))
        // --- god mode (synthetic world only) ---
        .route("/faucet", post(faucet))
        .route("/sim", get(sim_status))
        .route("/sim/start", post(sim_start))
        .route("/sim/stop", post(sim_stop))
        .route("/sim/seed", post(sim_seed))
        .route("/sim/intensity", post(sim_intensity))
        // --- minting ---
        .route("/minter", get(minter_status))
        .route("/minter/start", post(minter_start))
        .route("/minter/stop", post(minter_stop))
        // --- peers ---
        .route("/peers", get(peers))
        .route("/peers", post(add_peer))
        .with_state(state);

    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
        .await
        .unwrap_or_else(|e| panic!("http: cannot listen on 127.0.0.1:{port}: {e}"));
    println!("http: listening on http://127.0.0.1:{port}");
    axum::serve(listener, app).await.expect("http server runs forever");
}

async fn index() -> Html<&'static str> {
    Html(include_str!("../public/index.html"))
}

// ---------- helpers ----------

fn lock(state: &AppState) -> std::sync::MutexGuard<'_, Node> {
    state.node.lock().expect("node lock is never poisoned")
}

/// Queue a wallet-built transaction into the mempool and gossip it.
fn submit(
    state: &AppState,
    built: Option<Transaction>,
    fail_message: &str,
) -> ApiResult {
    let Some(tx) = built else {
        return bad_request(fail_message);
    };
    let result = {
        let mut node = lock(state);
        let ledger = node.blockchain.state().clone();
        node.mempool.add_transaction(tx.clone(), &ledger)
    };
    match result {
        Ok(_) => {
            broadcast_pool(&state.p2p, &state.node);
            (StatusCode::CREATED, Json(serde_json::to_value(&tx).expect("tx serializes")))
        }
        Err(error) => bad_request(error),
    }
}

// ---------- chain ----------

async fn blocks(State(state): State<AppState>) -> Json<Value> {
    let node = lock(&state);
    Json(serde_json::to_value(node.blockchain.blocks()).expect("blocks serialize"))
}

async fn block_by_hash(State(state): State<AppState>, Path(hash): Path<String>) -> ApiResult {
    let node = lock(&state);
    match node.blockchain.blocks().iter().find(|b| b.hash == hash) {
        Some(block) => ok(serde_json::to_value(block).expect("block serializes")),
        None => (StatusCode::NOT_FOUND, Json(json!({ "error": "block not found" }))),
    }
}

async fn utxos(State(state): State<AppState>) -> Json<Value> {
    let node = lock(&state);
    Json(serde_json::to_value(&node.blockchain.state().unspent_tx_outs).expect("utxos serialize"))
}

// ---------- economics & analytics ----------

async fn economics(State(state): State<AppState>) -> Json<Value> {
    let node = lock(&state);
    let snapshot = get_economic_snapshot(node.blockchain.blocks(), node.blockchain.state());
    Json(serde_json::to_value(snapshot).expect("snapshot serializes"))
}

async fn history(State(state): State<AppState>) -> Json<Value> {
    let node = lock(&state);
    Json(serde_json::to_value(get_economic_history(node.blockchain.blocks()))
        .expect("history serializes"))
}

async fn richlist(State(state): State<AppState>) -> Json<Value> {
    let node = lock(&state);
    let labels = node.simulator.labels(&node.wallet);
    let list = get_rich_list(&node.blockchain.state().unspent_tx_outs, &labels, 15);
    Json(serde_json::to_value(list).expect("richlist serializes"))
}

async fn lorenz(State(state): State<AppState>) -> Json<Value> {
    let node = lock(&state);
    Json(serde_json::to_value(get_lorenz(&node.blockchain.state().unspent_tx_outs))
        .expect("lorenz serializes"))
}

// ---------- market (AMM) ----------

async fn market(State(state): State<AppState>) -> Json<Value> {
    let node = lock(&state);
    let ledger = node.blockchain.state();
    let utxos = &ledger.unspent_tx_outs;
    Json(json!({
        "price": get_spot_price(&ledger.pool),
        "referencePrice": node.simulator.reference_price(),
        "reserveCoin": ledger.pool.reserve_coin,
        "reserveToken": ledger.pool.reserve_token,
        "totalShares": ledger.pool.total_shares,
        "tokenSupply": get_token_supply(ledger),
        "myShares": ledger.lp_shares.get(node.wallet.address()).copied().unwrap_or(0),
        "myCoin": node.wallet.balance(utxos, Asset::Coin),
        "myToken": node.wallet.balance(utxos, Asset::Token),
    }))
}

async fn market_history(State(state): State<AppState>) -> Json<Value> {
    let node = lock(&state);
    Json(serde_json::to_value(get_market_history(node.blockchain.blocks()))
        .expect("market history serializes"))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SwapBody {
    asset_in: Asset,
    amount_in: u64,
}

async fn swap(State(state): State<AppState>, Json(body): Json<SwapBody>) -> ApiResult {
    let built = {
        let node = lock(&state);
        let ledger = node.blockchain.state();
        node.wallet.create_swap(
            body.asset_in,
            body.amount_in,
            &ledger.unspent_tx_outs,
            &node.mempool,
            &ledger.pool,
            200, // 2% slippage tolerance
        )
    };
    submit(&state, built, "swap failed (no liquidity, insufficient balance, or amount too small)")
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LiquidityBody {
    action: String,
    amount_token: Option<u64>,
    initial_coin: Option<u64>,
    shares: Option<u64>,
}

async fn liquidity(State(state): State<AppState>, Json(body): Json<LiquidityBody>) -> ApiResult {
    match body.action.as_str() {
        "add" => {
            let Some(amount_token) = body.amount_token else {
                return bad_request("body must be {action:\"add\", amountToken:number, initialCoin?:number}");
            };
            let built = {
                let node = lock(&state);
                let ledger = node.blockchain.state();
                node.wallet.create_add_liquidity(
                    amount_token,
                    &ledger.unspent_tx_outs,
                    &node.mempool,
                    &ledger.pool,
                    body.initial_coin,
                )
            };
            submit(&state, built, "add liquidity failed (insufficient balance or wrong ratio)")
        }
        "remove" => {
            let Some(shares) = body.shares else {
                return bad_request("body must be {action:\"remove\", shares:number}");
            };
            let built = {
                let node = lock(&state);
                let ledger = node.blockchain.state();
                node.wallet.create_remove_liquidity(shares, &ledger.unspent_tx_outs, &node.mempool)
            };
            submit(&state, built, "remove liquidity failed (not enough shares or no COIN to authorise)")
        }
        _ => bad_request("action must be \"add\" or \"remove\""),
    }
}

#[derive(Deserialize)]
struct IssueBody {
    amount: u64,
}

async fn token_issue(State(state): State<AppState>, Json(body): Json<IssueBody>) -> ApiResult {
    let built = {
        let node = lock(&state);
        let ledger = node.blockchain.state();
        node.wallet.create_issue(body.amount, &ledger.unspent_tx_outs, &node.mempool)
    };
    submit(&state, built, "issue failed (exceeds token cap or no COIN to authorise)")
}

// ---------- limit order book ----------

/// Depth levels aggregated by price, plus this wallet's open orders.
fn book_view(book: &OrderBook, my_address: &str) -> Value {
    let levels = |orders: &[crate::orderbook::Order]| -> Vec<Value> {
        let mut levels: Vec<(u64, u64, usize)> = Vec::new(); // (price_milli, amount, orders)
        for order in orders {
            match levels.last_mut() {
                Some(level) if level.0 == order.price_milli => {
                    level.1 += order.remaining;
                    level.2 += 1;
                }
                _ => levels.push((order.price_milli, order.remaining, 1)),
            }
        }
        levels
            .into_iter()
            .map(|(price_milli, amount, orders)| {
                json!({
                    "priceMilli": price_milli,
                    "price": price_milli as f64 / PRICE_SCALE as f64,
                    "amount": amount,
                    "orders": orders,
                })
            })
            .collect()
    };
    let my_orders: Vec<Value> = book
        .bids
        .iter()
        .chain(book.asks.iter())
        .filter(|o| o.owner == my_address)
        .map(|o| {
            json!({
                "id": o.id,
                "side": o.side,
                "priceMilli": o.price_milli,
                "price": o.price_milli as f64 / PRICE_SCALE as f64,
                "remaining": o.remaining,
                "escrow": o.escrow,
            })
        })
        .collect();
    let best_bid = book.best_bid().map(|o| o.price_milli as f64 / PRICE_SCALE as f64);
    let best_ask = book.best_ask().map(|o| o.price_milli as f64 / PRICE_SCALE as f64);
    json!({
        "bids": levels(&book.bids),
        "asks": levels(&book.asks),
        "myOrders": my_orders,
        "bestBid": best_bid,
        "bestAsk": best_ask,
        "spread": match (best_bid, best_ask) {
            (Some(b), Some(a)) => Some(a - b),
            _ => None,
        },
        "coinEscrow": book.coin_escrow_total(),
        "tokenEscrow": book.token_escrow_total(),
    })
}

async fn orderbook(State(state): State<AppState>) -> Json<Value> {
    let node = lock(&state);
    Json(book_view(&node.blockchain.state().book, node.wallet.address()))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlaceOrderBody {
    side: Side,
    amount: u64,
    /// Price in COIN per TOKEN (the UI's natural unit)…
    price: Option<f64>,
    /// …or exact milli-COIN per TOKEN for integer-precise callers.
    price_milli: Option<u64>,
}

async fn place_order(State(state): State<AppState>, Json(body): Json<PlaceOrderBody>) -> ApiResult {
    let price_milli = match (body.price_milli, body.price) {
        (Some(milli), _) => milli,
        (None, Some(price)) if price > 0.0 => (price * PRICE_SCALE as f64).round() as u64,
        _ => return bad_request("body must include price (COIN/TOKEN) or priceMilli"),
    };
    let built = {
        let node = lock(&state);
        let ledger = node.blockchain.state();
        node.wallet.create_place_order(
            body.side,
            price_milli,
            body.amount,
            &ledger.unspent_tx_outs,
            &node.mempool,
        )
    };
    submit(&state, built, "order failed (insufficient balance for the escrow, or zero value)")
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CancelOrderBody {
    order_id: String,
}

async fn cancel_order(State(state): State<AppState>, Json(body): Json<CancelOrderBody>) -> ApiResult {
    let built = {
        let node = lock(&state);
        let ledger = node.blockchain.state();
        node.wallet.create_cancel_order(
            &body.order_id,
            &ledger.book,
            &ledger.unspent_tx_outs,
            &node.mempool,
        )
    };
    submit(&state, built, "cancel failed (unknown order, not yours, or no COIN to authorise)")
}

// ---------- wallet ----------

async fn address(State(state): State<AppState>) -> Json<Value> {
    let node = lock(&state);
    Json(json!({ "address": node.wallet.address() }))
}

async fn my_balance(State(state): State<AppState>) -> Json<Value> {
    let node = lock(&state);
    Json(json!({
        "address": node.wallet.address(),
        "balance": node.wallet.balance(&node.blockchain.state().unspent_tx_outs, Asset::Coin),
    }))
}

async fn balance_of(State(state): State<AppState>, Path(address): Path<String>) -> Json<Value> {
    let node = lock(&state);
    Json(json!({
        "address": address,
        "balance": get_balance(&address, &node.blockchain.state().unspent_tx_outs, Asset::Coin),
    }))
}

// ---------- transactions ----------

async fn pool(State(state): State<AppState>) -> Json<Value> {
    let node = lock(&state);
    Json(serde_json::to_value(node.mempool.transactions()).expect("pool serializes"))
}

#[derive(Deserialize)]
struct SendBody {
    address: String,
    amount: u64,
    fee: Option<u64>,
}

async fn create_transaction(State(state): State<AppState>, Json(body): Json<SendBody>) -> ApiResult {
    let built = {
        let node = lock(&state);
        let ledger = node.blockchain.state();
        node.wallet.create_transaction(
            &body.address,
            body.amount,
            &ledger.unspent_tx_outs,
            &node.mempool,
            body.fee.unwrap_or(0),
            Asset::Coin,
        )
    };
    submit(&state, built, "could not create transaction (bad address/amount or insufficient balance)")
}

// ---------- god mode: faucet (synthetic world only) ----------
// The Treasury (this node's minted balance) distributes coins to any address.

#[derive(Deserialize)]
struct FaucetBody {
    address: String,
    amount: u64,
}

async fn faucet(State(state): State<AppState>, Json(body): Json<FaucetBody>) -> ApiResult {
    let built = {
        let node = lock(&state);
        let ledger = node.blockchain.state();
        node.wallet.create_transaction(
            &body.address,
            body.amount,
            &ledger.unspent_tx_outs,
            &node.mempool,
            0,
            Asset::Coin,
        )
    };
    submit(&state, built, "faucet failed — treasury balance too low (mint some blocks first)")
}

// ---------- economy simulator ----------

async fn sim_status(State(state): State<AppState>) -> Json<Value> {
    let node = lock(&state);
    Json(json!({
        "running": node.simulator.is_running(),
        "intensity": node.simulator.intensity(),
        "seeded": node.simulator.has_seeded(),
        "actors": serde_json::to_value(node.simulator.summaries(&node.blockchain))
            .expect("actors serialize"),
    }))
}

async fn sim_start(State(state): State<AppState>) -> Json<Value> {
    lock(&state).simulator.start();
    Json(json!({ "running": true }))
}

async fn sim_stop(State(state): State<AppState>) -> Json<Value> {
    lock(&state).simulator.stop();
    Json(json!({ "running": false }))
}

async fn sim_seed(State(state): State<AppState>) -> ApiResult {
    let funded = {
        let mut guard = lock(&state);
        let Node { blockchain, mempool, simulator, wallet, .. } = &mut *guard;
        simulator.seed(blockchain, mempool, wallet)
    };
    if funded > 0 {
        broadcast_pool(&state.p2p, &state.node);
        ok(json!({ "funded": funded }))
    } else {
        bad_request("treasury too poor — mint blocks first")
    }
}

#[derive(Deserialize)]
struct IntensityBody {
    intensity: u32,
}

async fn sim_intensity(State(state): State<AppState>, Json(body): Json<IntensityBody>) -> Json<Value> {
    let mut node = lock(&state);
    node.simulator.set_intensity(body.intensity);
    Json(json!({ "intensity": node.simulator.intensity() }))
}

// ---------- minting ----------

async fn minter_status(State(state): State<AppState>) -> Json<Value> {
    let node = lock(&state);
    Json(json!({ "minting": node.minting, "address": node.wallet.address() }))
}

async fn minter_start(State(state): State<AppState>) -> Json<Value> {
    lock(&state).minting = true;
    println!("mint: minting started");
    Json(json!({ "minting": true }))
}

async fn minter_stop(State(state): State<AppState>) -> Json<Value> {
    lock(&state).minting = false;
    println!("mint: minting stopped");
    Json(json!({ "minting": false }))
}

// ---------- peers ----------

async fn peers(State(state): State<AppState>) -> Json<Value> {
    Json(serde_json::to_value(state.p2p.peer_labels()).expect("labels serialize"))
}

#[derive(Deserialize)]
struct PeerBody {
    peer: String,
}

async fn add_peer(State(state): State<AppState>, Json(body): Json<PeerBody>) -> ApiResult {
    if !body.peer.starts_with("ws://") {
        return bad_request("body must be {peer: \"ws://host:port\"}");
    }
    connect_to_peer(body.peer.clone(), state.node.clone(), state.p2p.clone());
    ok(json!({ "connectingTo": body.peer }))
}
