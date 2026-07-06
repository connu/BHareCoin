//! The agent-based economy simulator — the payoff of a synthetic world. A real
//! blockchain waits for real humans to transact; here we populate the economy
//! with autonomous actors of different wealth and behaviour, so the analytics
//! (velocity, fee markets, wealth inequality, market microstructure) have a
//! living economy to measure.
//!
//! Every actor is a real wallet with a real keypair signing real transactions
//! against the real ledger — nothing here bypasses consensus. We just have a
//! god's-eye ability to CREATE participants and fund them, which no production
//! chain can (or should) do.
//!
//! New in the Rust rebuild: actors trade BOTH market structures. Arbitrageurs
//! hit the AMM pool toward a drifting fair value, while makers rest limit
//! orders around it on the order book (and cancel them when they go stale) —
//! so the book has a live spread to watch.

use std::collections::HashMap;
use std::path::Path;

use rand::Rng;

use crate::amm::get_spot_price;
use crate::blockchain::Blockchain;
use crate::ledger::get_token_supply;
use crate::mempool::Mempool;
use crate::orderbook::PRICE_SCALE;
use crate::transaction::{Asset, Side, Transaction};
use crate::wallet::Wallet;

// Market bootstrap sizing (COIN/TOKEN). Deliberately small so the pool forms
// within a minute or two of minting.
const INITIAL_TOKEN_ISSUE: u64 = 200_000;
const INITIAL_POOL_COIN: u64 = 800;
const INITIAL_POOL_TOKEN: u64 = 800; // 1:1 → initial price of 1.0 COIN per TOKEN
const ACTOR_TOKEN_GRANT: u64 = 200;

struct ActorProfile {
    name: &'static str,
    /// Relative share of the treasury's seed funding — the source of the
    /// economy's initial inequality (a whale starts with far more than a
    /// retail actor).
    weight: u64,
    /// Rough probability this actor initiates an action on a given tick.
    activity: f64,
}

const PROFILES: [ActorProfile; 10] = [
    ActorProfile { name: "Whale", weight: 40, activity: 0.2 },
    ActorProfile { name: "Exchange", weight: 25, activity: 0.9 },
    ActorProfile { name: "Merchant", weight: 8, activity: 0.7 },
    ActorProfile { name: "Fund", weight: 15, activity: 0.4 },
    ActorProfile { name: "Alice", weight: 3, activity: 0.6 },
    ActorProfile { name: "Bob", weight: 3, activity: 0.6 },
    ActorProfile { name: "Carol", weight: 2, activity: 0.5 },
    ActorProfile { name: "Dave", weight: 2, activity: 0.5 },
    ActorProfile { name: "Erin", weight: 1, activity: 0.4 },
    ActorProfile { name: "Frank", weight: 1, activity: 0.4 },
];

pub struct Actor {
    pub name: &'static str,
    pub wallet: Wallet,
}

#[derive(serde::Serialize)]
pub struct ActorSummary {
    pub name: &'static str,
    pub address: String,
    pub balance: u64,
}

pub struct EconomySimulator {
    pub actors: Vec<Actor>,
    running: bool,
    intensity: u32, // action attempts per tick
    seeded: bool,
    token_distributed: bool,
    /// A slowly drifting "fair value" the actors trade toward.
    reference_price: f64,
}

impl EconomySimulator {
    pub fn new(key_dir: &Path) -> std::io::Result<EconomySimulator> {
        let actors = PROFILES
            .iter()
            .map(|profile| {
                let key_file = key_dir.join(format!("{}.key", profile.name.to_lowercase()));
                Ok(Actor { name: profile.name, wallet: Wallet::open(&key_file)? })
            })
            .collect::<std::io::Result<Vec<Actor>>>()?;
        Ok(EconomySimulator {
            actors,
            running: false,
            intensity: 3,
            seeded: false,
            token_distributed: false,
            reference_price: 1.0,
        })
    }

    pub fn is_running(&self) -> bool {
        self.running
    }

    pub fn intensity(&self) -> u32 {
        self.intensity
    }

    pub fn set_intensity(&mut self, value: u32) {
        self.intensity = value.clamp(1, 20);
    }

    pub fn start(&mut self) {
        self.running = true;
        println!("sim:  economy simulator started");
    }

    pub fn stop(&mut self) {
        self.running = false;
        println!("sim:  economy simulator stopped");
    }

    pub fn has_seeded(&self) -> bool {
        self.seeded
    }

    /// The "fair value" the actors push prices toward — exposed for the
    /// dashboard so you can see both markets chase it.
    pub fn reference_price(&self) -> f64 {
        self.reference_price
    }

    /// Address → label map so the analytics can name the actors (and treasury).
    pub fn labels(&self, treasury: &Wallet) -> HashMap<String, String> {
        let mut labels = HashMap::new();
        labels.insert(treasury.address().to_owned(), "Treasury".to_owned());
        for actor in &self.actors {
            labels.insert(actor.wallet.address().to_owned(), actor.name.to_owned());
        }
        labels
    }

    pub fn summaries(&self, blockchain: &Blockchain) -> Vec<ActorSummary> {
        let utxos = &blockchain.state().unspent_tx_outs;
        self.actors
            .iter()
            .map(|actor| ActorSummary {
                name: actor.name,
                address: actor.wallet.address().to_owned(),
                balance: actor.wallet.balance(utxos, Asset::Coin),
            })
            .collect()
    }

    /// Distribute treasury funds to actors by profile weight — the "big bang"
    /// that creates the starting wealth distribution. Requires the treasury to
    /// have minted enough first. Returns how many actors were funded.
    pub fn seed(
        &mut self,
        blockchain: &Blockchain,
        mempool: &mut Mempool,
        treasury: &Wallet,
    ) -> usize {
        const PER_WEIGHT_UNIT: u64 = 20;
        let treasury_balance = treasury.balance(&blockchain.state().unspent_tx_outs, Asset::Coin);
        let total_weight: u64 = PROFILES.iter().map(|p| p.weight).sum();
        let budget = treasury_balance
            .saturating_sub(10)
            .min(total_weight * PER_WEIGHT_UNIT);
        if budget <= total_weight {
            println!("sim:  treasury too poor to seed — mint some blocks first");
            return 0;
        }
        let mut funded = 0;
        for (profile, actor) in PROFILES.iter().zip(&self.actors) {
            let amount = profile.weight * budget / total_weight;
            if amount == 0 {
                continue;
            }
            let tx = treasury.create_transaction(
                actor.wallet.address(),
                amount,
                &blockchain.state().unspent_tx_outs,
                mempool,
                0,
                Asset::Coin,
            );
            if let Some(tx) = tx {
                if mempool.add_transaction(tx, blockchain.state()) == Ok(true) {
                    funded += 1;
                }
            }
        }
        if funded > 0 {
            self.seeded = true;
            println!("sim:  seeded {funded} actors from treasury");
        }
        funded
    }

    /// Bring the market to life in phases as the treasury accrues funds: mint
    /// the token, seed the liquidity pool, then hand each trader some
    /// inventory. One action per tick, each gated on the current on-chain
    /// state so block timing never breaks it. Returns true if it acted
    /// (consuming the tick).
    fn bootstrap_market(
        &mut self,
        blockchain: &Blockchain,
        mempool: &mut Mempool,
        treasury: &Wallet,
    ) -> bool {
        let state = blockchain.state();
        let utxos = &state.unspent_tx_outs;
        let treasury_coin = treasury.balance(utxos, Asset::Coin);
        let treasury_token = treasury.balance(utxos, Asset::Token);

        if get_token_supply(state) == 0 {
            if treasury_coin < INITIAL_POOL_COIN + 200 {
                return false;
            }
            if let Some(tx) = treasury.create_issue(INITIAL_TOKEN_ISSUE, utxos, mempool) {
                if mempool.add_transaction(tx, state) == Ok(true) {
                    println!("sim:  issued initial TOKEN supply");
                }
            }
            return true;
        }
        if state.pool.total_shares == 0 {
            if treasury_token < INITIAL_POOL_TOKEN || treasury_coin < INITIAL_POOL_COIN {
                return false;
            }
            let tx = treasury.create_add_liquidity(
                INITIAL_POOL_TOKEN,
                utxos,
                mempool,
                &state.pool,
                Some(INITIAL_POOL_COIN),
            );
            if let Some(tx) = tx {
                if mempool.add_transaction(tx, state) == Ok(true) {
                    println!("sim:  seeded the AMM liquidity pool");
                }
            }
            return true;
        }
        if !self.token_distributed {
            let target = self
                .actors
                .iter()
                .find(|a| a.wallet.balance(utxos, Asset::Token) == 0);
            let Some(target) = target else {
                self.token_distributed = true;
                return false;
            };
            if treasury_token < ACTOR_TOKEN_GRANT {
                return false;
            }
            let tx = treasury.create_transaction(
                target.wallet.address(),
                ACTOR_TOKEN_GRANT,
                utxos,
                mempool,
                0,
                Asset::Token,
            );
            if let Some(tx) = tx {
                let _ = mempool.add_transaction(tx, state);
            }
            return true;
        }
        false
    }

    /// One simulation step: bootstrap the market if it isn't ready, otherwise
    /// a mix of AMM trades (arbitrage toward the drifting reference), limit
    /// orders resting around it, cancels of stale orders, and plain
    /// transfers. Returns the number of transactions submitted.
    pub fn tick(
        &mut self,
        blockchain: &Blockchain,
        mempool: &mut Mempool,
        treasury: &Wallet,
    ) -> usize {
        if !self.running || self.actors.len() < 2 {
            return 0;
        }
        if self.bootstrap_market(blockchain, mempool, treasury) {
            return 0;
        }

        let mut rng = rand::thread_rng();
        // Bounded random walk of the reference price the actors chase.
        self.reference_price = (self.reference_price
            * (1.0 + (rng.gen::<f64>() - 0.5) * 0.05))
            .clamp(0.25, 4.0);

        let mut submitted = 0;
        for _ in 0..self.intensity {
            let pick = rng.gen_range(0..self.actors.len());
            let profile = &PROFILES[pick];
            if rng.gen::<f64>() > profile.activity {
                continue;
            }
            let actor = &self.actors[pick];
            let action: f64 = rng.gen();
            let tx = if action < 0.40 {
                self.build_amm_trade(actor, blockchain, mempool, &mut rng)
            } else if action < 0.65 {
                self.build_limit_order(actor, blockchain, mempool, &mut rng)
            } else if action < 0.75 {
                self.build_cancel(actor, blockchain, mempool)
            } else {
                self.build_transfer(actor, blockchain, mempool, &mut rng)
            };
            if let Some(tx) = tx {
                if mempool.add_transaction(tx, blockchain.state()) == Ok(true) {
                    submitted += 1;
                }
            }
        }
        submitted
    }

    fn build_transfer(
        &self,
        actor: &Actor,
        blockchain: &Blockchain,
        mempool: &Mempool,
        rng: &mut impl Rng,
    ) -> Option<Transaction> {
        let utxos = &blockchain.state().unspent_tx_outs;
        let balance = actor.wallet.balance(utxos, Asset::Coin);
        if balance < 5 {
            return None;
        }
        let receiver = self
            .actors
            .iter()
            .filter(|a| a.name != actor.name)
            .nth(rng.gen_range(0..self.actors.len() - 1))?;
        let amount = (balance * rng.gen_range(1..=15) / 100).max(1);
        let fee = rng.gen_range(1..=3);
        actor.wallet.create_transaction(
            receiver.wallet.address(),
            amount,
            utxos,
            mempool,
            fee,
            Asset::Coin,
        )
    }

    /// Arbitrage logic: if the pool price is below fair value, TOKEN is cheap
    /// so buy it (pushing the price up); if above, sell (pushing it down).
    /// Near fair value, trade randomly (noise). This is what keeps the pool
    /// price honest.
    fn build_amm_trade(
        &self,
        actor: &Actor,
        blockchain: &Blockchain,
        mempool: &Mempool,
        rng: &mut impl Rng,
    ) -> Option<Transaction> {
        let state = blockchain.state();
        let pool = &state.pool;
        if pool.total_shares == 0 {
            return self.build_transfer(actor, blockchain, mempool, rng);
        }
        let utxos = &state.unspent_tx_outs;
        let spot = get_spot_price(pool);
        let coin = actor.wallet.balance(utxos, Asset::Coin);
        let token = actor.wallet.balance(utxos, Asset::Token);
        let buy_token = if spot < self.reference_price * 0.99 {
            true
        } else if spot > self.reference_price * 1.01 {
            false
        } else {
            rng.gen::<bool>()
        };

        let (asset_in, balance) = if buy_token { (Asset::Coin, coin) } else { (Asset::Token, token) };
        if balance < 5 {
            return None;
        }
        let amount_in = (balance * rng.gen_range(2..=12) / 100).max(1);
        actor.wallet.create_swap(asset_in, amount_in, utxos, mempool, pool, 200)
    }

    /// Market making: rest a limit order just off fair value — buys below,
    /// sells above — so the book carries a live two-sided spread.
    fn build_limit_order(
        &self,
        actor: &Actor,
        blockchain: &Blockchain,
        mempool: &Mempool,
        rng: &mut impl Rng,
    ) -> Option<Transaction> {
        let state = blockchain.state();
        let utxos = &state.unspent_tx_outs;
        let side = if rng.gen::<bool>() { Side::Buy } else { Side::Sell };
        // Quote 0.5%–4% away from fair value on the passive side.
        let offset = rng.gen_range(0.005..0.04);
        let price = match side {
            Side::Buy => self.reference_price * (1.0 - offset),
            Side::Sell => self.reference_price * (1.0 + offset),
        };
        let price_milli = ((price * PRICE_SCALE as f64).round() as u64).max(1);
        let amount = match side {
            Side::Buy => {
                let coin = actor.wallet.balance(utxos, Asset::Coin);
                if coin < 10 {
                    return None;
                }
                let budget = (coin * rng.gen_range(2..=10) / 100).max(1);
                (budget * PRICE_SCALE / price_milli).max(1)
            }
            Side::Sell => {
                let token = actor.wallet.balance(utxos, Asset::Token);
                if token < 10 {
                    return None;
                }
                (token * rng.gen_range(2..=10) / 100).max(1)
            }
        };
        actor.wallet.create_place_order(side, price_milli, amount, utxos, mempool)
    }

    /// Cancel our oldest order that has drifted >10% from fair value — stale
    /// quotes are how market makers get picked off.
    fn build_cancel(
        &self,
        actor: &Actor,
        blockchain: &Blockchain,
        mempool: &Mempool,
    ) -> Option<Transaction> {
        let state = blockchain.state();
        let book = &state.book;
        let me = actor.wallet.address();
        let stale = book
            .bids
            .iter()
            .chain(book.asks.iter())
            .filter(|o| o.owner == me)
            .find(|o| {
                let price = o.price_milli as f64 / PRICE_SCALE as f64;
                (price - self.reference_price).abs() / self.reference_price > 0.10
            })?;
        actor
            .wallet
            .create_cancel_order(&stale.id, book, &state.unspent_tx_outs, mempool)
    }
}
