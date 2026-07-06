//! Pure analytics over the chain and ledger. None of this affects consensus —
//! it's the macroeconomist's view of the synthetic economy, the kind of
//! instrumentation a real chain can only approximate with off-chain indexers.
//! Floats are fine here: analytics never feed back into consensus.

use std::collections::HashMap;

use serde::Serialize;

use crate::amm::get_spot_price;
use crate::block::Block;
use crate::ledger::{process_transactions, LedgerState};
use crate::monetary::{
    blocks_until_next_halving, get_block_reward, get_cumulative_reward, get_max_supply,
    HALVING_INTERVAL,
};
use crate::transaction::{is_coinbase, Asset, Transaction, TxKind, UnspentTxOut};

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct AddressBalance {
    pub address: String,
    pub balance: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// Wealth is measured in COIN (the native money); TOKEN is a separate asset
/// and is excluded from supply, balances, and inequality figures.
pub fn get_balances_by_address(unspent_tx_outs: &[UnspentTxOut]) -> HashMap<String, u64> {
    let mut balances = HashMap::new();
    for u in unspent_tx_outs.iter().filter(|u| u.asset_id == Asset::Coin) {
        *balances.entry(u.address.clone()).or_insert(0) += u.amount;
    }
    balances
}

pub fn get_rich_list(
    unspent_tx_outs: &[UnspentTxOut],
    labels: &HashMap<String, String>,
    top_n: usize,
) -> Vec<AddressBalance> {
    let mut list: Vec<AddressBalance> = get_balances_by_address(unspent_tx_outs)
        .into_iter()
        .map(|(address, balance)| AddressBalance {
            label: labels.get(&address).cloned(),
            address,
            balance,
        })
        .collect();
    list.sort_by(|a, b| b.balance.cmp(&a.balance).then(a.address.cmp(&b.address)));
    list.truncate(top_n);
    list
}

/// Total COIN in existence = coins in wallets PLUS coins locked in the AMM
/// pool PLUS coins escrowed in resting buy orders. Locked coins still exist,
/// so they must be counted for the supply identity (total COIN == cumulative
/// subsidy) to hold.
pub fn get_total_supply(state: &LedgerState) -> u64 {
    state
        .unspent_tx_outs
        .iter()
        .filter(|u| u.asset_id == Asset::Coin)
        .map(|u| u.amount)
        .sum::<u64>()
        + state.pool.reserve_coin
        + state.book.coin_escrow_total()
}

/// The Gini coefficient: 0 = perfect equality (everyone holds the same),
/// 1 = one address holds everything. The canonical measure of inequality, and
/// something you can watch move in real time here as the economy runs.
pub fn get_gini(balances: &[u64]) -> f64 {
    let mut positive: Vec<u64> = balances.iter().copied().filter(|&b| b > 0).collect();
    positive.sort_unstable();
    let n = positive.len();
    if n == 0 {
        return 0.0;
    }
    let total: u128 = positive.iter().map(|&b| u128::from(b)).sum();
    if total == 0 {
        return 0.0;
    }
    // G = (2 * Σ i*xᵢ) / (n * Σ xᵢ)  −  (n + 1) / n , for i = 1..n ascending.
    let weighted: u128 = positive
        .iter()
        .enumerate()
        .map(|(i, &b)| (i as u128 + 1) * u128::from(b))
        .sum();
    (2.0 * weighted as f64) / (n as f64 * total as f64) - (n as f64 + 1.0) / n as f64
}

#[derive(Serialize, Clone, Copy)]
pub struct LorenzPoint {
    pub population: f64,
    pub wealth: f64,
}

/// The Lorenz curve: for the poorest p% of holders, what share of total wealth
/// do they own? The diagonal is perfect equality; the gap below it is the Gini.
pub fn get_lorenz_curve(balances: &[u64]) -> Vec<LorenzPoint> {
    let mut positive: Vec<u64> = balances.iter().copied().filter(|&b| b > 0).collect();
    positive.sort_unstable();
    let n = positive.len();
    let total: u128 = positive.iter().map(|&b| u128::from(b)).sum();
    let mut points = vec![LorenzPoint { population: 0.0, wealth: 0.0 }];
    if n == 0 || total == 0 {
        return points;
    }
    let mut cumulative = 0u128;
    for (i, &b) in positive.iter().enumerate() {
        cumulative += u128::from(b);
        points.push(LorenzPoint {
            population: (i + 1) as f64 / n as f64,
            wealth: cumulative as f64 / total as f64,
        });
    }
    points
}

/// Fees collected in a block = coinbase payout − block subsidy. Clean, because
/// the coinbase output is exactly reward+fees by construction.
fn get_block_fees(block: &Block) -> u64 {
    let coinbase_out = block
        .data
        .first()
        .and_then(|tx| tx.tx_outs.first())
        .map(|out| out.amount)
        .unwrap_or(0);
    coinbase_out.saturating_sub(get_block_reward(block.index))
}

/// Value moved by ordinary (non-coinbase) transactions in a block — a proxy
/// for economic throughput, feeding the velocity-of-money estimate.
fn get_block_volume(block: &Block) -> u64 {
    block
        .data
        .iter()
        .filter(|tx| !is_coinbase(tx))
        .map(|tx| tx.tx_outs.iter().map(|o| o.amount).sum::<u64>())
        .sum()
}

#[derive(Serialize, Clone, Copy)]
pub struct SeriesPoint {
    pub index: u64,
    pub value: f64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EconomicHistory {
    pub supply: Vec<SeriesPoint>,
    pub reward: Vec<SeriesPoint>,
    pub difficulty: Vec<SeriesPoint>,
    pub block_time: Vec<SeriesPoint>,
    pub fees: Vec<SeriesPoint>,
    pub volume: Vec<SeriesPoint>,
}

pub fn get_economic_history(blocks: &[Block]) -> EconomicHistory {
    let point = |index: u64, value: f64| SeriesPoint { index, value };
    let mut history = EconomicHistory {
        supply: vec![],
        reward: vec![],
        difficulty: vec![],
        block_time: vec![],
        fees: vec![],
        volume: vec![],
    };
    for (i, block) in blocks.iter().enumerate() {
        history.supply.push(point(block.index, get_cumulative_reward(block.index) as f64));
        history.reward.push(point(block.index, get_block_reward(block.index) as f64));
        history.difficulty.push(point(block.index, block.difficulty as f64));
        history.fees.push(point(block.index, get_block_fees(block) as f64));
        history.volume.push(point(block.index, get_block_volume(block) as f64));
        // Skip the genesis→block-1 gap: genesis is dated years ago, so that
        // one interval is astronomically large and would flatten the chart.
        if let Some(previous) = i.checked_sub(1).map(|p| &blocks[p]) {
            if previous.index != 0 {
                history.block_time.push(point(
                    block.index,
                    (block.timestamp - previous.timestamp).max(0) as f64,
                ));
            }
        }
    }
    history
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EconomicSnapshot {
    pub height: u64,
    pub total_supply: u64,
    pub max_supply: u64,
    pub supply_issued_pct: f64,
    pub block_reward: u64,
    pub halving_interval: u64,
    pub blocks_until_halving: u64,
    pub holders: usize,
    pub gini: f64,
    pub avg_block_time: f64,
    pub total_transactions: usize,
    pub total_fees_collected: u64,
    pub issuance_per_block_pct: f64,
    pub velocity: f64,
}

pub fn get_economic_snapshot(blocks: &[Block], state: &LedgerState) -> EconomicSnapshot {
    let height = blocks.last().map(|b| b.index).unwrap_or(0);
    let total_supply = get_total_supply(state);
    let balances: Vec<u64> = get_balances_by_address(&state.unspent_tx_outs)
        .into_values()
        .collect();

    // Average interval over the last 20 blocks (recent, not lifetime).
    let recent = &blocks[blocks.len().saturating_sub(21)..];
    let intervals: Vec<i64> = recent
        .windows(2)
        .map(|w| (w[1].timestamp - w[0].timestamp).max(0))
        .collect();
    let avg_block_time = if intervals.is_empty() {
        0.0
    } else {
        intervals.iter().sum::<i64>() as f64 / intervals.len() as f64
    };

    let total_transactions: usize = blocks
        .iter()
        .map(|b| b.data.iter().filter(|tx| !is_coinbase(tx)).count())
        .sum();
    let total_fees_collected: u64 = blocks.iter().map(get_block_fees).sum();

    // Newly issued coins per block as a share of current supply. Trends down
    // as supply grows and the subsidy halves — disinflation you can watch.
    let reward_now = get_block_reward(height);
    let issuance_per_block_pct = if total_supply > 0 {
        reward_now as f64 / total_supply as f64 * 100.0
    } else {
        0.0
    };

    // Velocity ≈ value transacted in the recent window ÷ supply, per block.
    let recent_volume: u64 = recent.iter().map(get_block_volume).sum();
    let velocity = if total_supply > 0 {
        recent_volume as f64 / total_supply as f64
    } else {
        0.0
    };

    EconomicSnapshot {
        height,
        total_supply,
        max_supply: get_max_supply(),
        supply_issued_pct: total_supply as f64 / get_max_supply() as f64 * 100.0,
        block_reward: reward_now,
        halving_interval: HALVING_INTERVAL,
        blocks_until_halving: blocks_until_next_halving(height),
        holders: balances.iter().filter(|&&b| b > 0).count(),
        gini: get_gini(&balances),
        avg_block_time,
        total_transactions,
        total_fees_collected,
        issuance_per_block_pct,
        velocity,
    }
}

pub fn get_lorenz(unspent_tx_outs: &[UnspentTxOut]) -> Vec<LorenzPoint> {
    let balances: Vec<u64> = get_balances_by_address(unspent_tx_outs).into_values().collect();
    get_lorenz_curve(&balances)
}

#[derive(Serialize, Clone, Copy)]
#[serde(rename_all = "camelCase")]
pub struct MarketPoint {
    pub index: u64,
    /// COIN per TOKEN (pool spot price after the block).
    pub price: f64,
    /// COIN value swapped in the block (AMM).
    pub volume: u64,
    /// COIN value filled on the order book in the block.
    pub book_volume: u64,
    pub reserve_coin: u64,
    pub reserve_token: u64,
}

/// COIN value an order-book transaction moved: for a fill, the sum of COIN
/// payouts is not directly visible here, so approximate with the taker's
/// crossed value at the pool price — instead we measure exactly by replaying:
/// the COIN escrow delta of the book plus COIN paid out is complex, so we use
/// the simple, well-defined proxy: COIN value of TOKEN filled at the block's
/// closing price.
fn get_book_volume(block: &Block, price: f64) -> u64 {
    block
        .data
        .iter()
        .filter_map(|tx| match &tx.kind {
            TxKind::PlaceOrder { amount, .. } => Some(*amount),
            _ => None,
        })
        .map(|token_amount| (token_amount as f64 * price).round() as u64)
        .sum()
}

/// Replay the chain to reconstruct the pool price after every block — the
/// market analogue of get_economic_history. Only samples begin once the pool
/// is seeded.
pub fn get_market_history(blocks: &[Block]) -> Vec<MarketPoint> {
    let mut state = LedgerState::default();
    let mut points = Vec::new();
    for block in blocks.iter().skip(1) {
        let Ok(updated) = process_transactions(&block.data, &state, block.index) else {
            continue;
        };
        state = updated;
        if state.pool.total_shares == 0 {
            continue;
        }
        let price = get_spot_price(&state.pool);
        let volume: u64 = block
            .data
            .iter()
            .filter_map(|tx: &Transaction| match tx.kind {
                TxKind::Swap { asset_in, amount_in, .. } => Some(match asset_in {
                    Asset::Coin => amount_in,
                    Asset::Token => (amount_in as f64 * price).round() as u64,
                }),
                _ => None,
            })
            .sum();
        points.push(MarketPoint {
            index: block.index,
            price,
            volume,
            book_volume: get_book_volume(block, price),
            reserve_coin: state.pool.reserve_coin,
            reserve_token: state.pool.reserve_token,
        });
    }
    points
}
