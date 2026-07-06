//! Keys, per-asset balances, and builders that assemble and sign every
//! transaction kind — including the new limit-order operations.

use std::fs;
use std::path::Path;

use crate::amm::{get_swap_output, Pool};
use crate::crypto::{
    generate_private_key, is_valid_address, public_key_from_private, sign_message,
};
use crate::mempool::Mempool;
use crate::orderbook::{coin_escrow, OrderBook};
use crate::transaction::{
    get_balance, get_transaction_id, Asset, Side, Transaction, TxIn, TxOut, TxKind, UnspentTxOut,
};

pub struct Wallet {
    private_key: String,
    address: String,
}

impl Wallet {
    /// Loads the private key from disk, or generates and saves a new one.
    pub fn open(key_file: &Path) -> std::io::Result<Wallet> {
        let private_key = if key_file.exists() {
            let key = fs::read_to_string(key_file)?.trim().to_owned();
            if key.len() != 64 || !key.chars().all(|c| c.is_ascii_hexdigit()) {
                return Err(std::io::Error::other(format!(
                    "wallet file {} does not contain a valid key",
                    key_file.display()
                )));
            }
            key
        } else {
            let key = generate_private_key();
            if let Some(parent) = key_file.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(key_file, format!("{key}\n"))?;
            println!("new wallet created at {}", key_file.display());
            key
        };
        let address = public_key_from_private(&private_key)
            .ok_or_else(|| std::io::Error::other("wallet key is not a valid secp256k1 scalar"))?;
        Ok(Wallet { private_key, address })
    }

    pub fn address(&self) -> &str {
        &self.address
    }

    pub fn balance(&self, unspent_tx_outs: &[UnspentTxOut], asset_id: Asset) -> u64 {
        get_balance(&self.address, unspent_tx_outs, asset_id)
    }

    // ----- helpers -----

    /// Outputs already promised to pending pool transactions — never
    /// double-spend against ourselves.
    fn pending_spent(mempool: &Mempool) -> Vec<(String, u64)> {
        mempool
            .transactions()
            .iter()
            .flat_map(|tx| tx.tx_ins.iter())
            .map(|tx_in| (tx_in.tx_out_id.clone(), tx_in.tx_out_index))
            .collect()
    }

    /// Gather our own unspent outputs of one asset until they cover `target`.
    fn select(
        &self,
        unspent_tx_outs: &[UnspentTxOut],
        asset_id: Asset,
        target: u64,
        spent: &[(String, u64)],
    ) -> Option<(Vec<UnspentTxOut>, u64)> {
        let mut inputs = Vec::new();
        let mut gathered = 0u64;
        for u in unspent_tx_outs.iter().filter(|u| {
            u.address == self.address
                && u.asset_id == asset_id
                && !spent.contains(&(u.tx_out_id.clone(), u.tx_out_index))
        }) {
            inputs.push(u.clone());
            gathered += u.amount;
            if gathered >= target {
                return Some((inputs, gathered));
            }
        }
        None
    }

    /// Assemble, id, and sign a transaction from selected inputs.
    fn assemble(&self, inputs: &[UnspentTxOut], tx_outs: Vec<TxOut>, kind: TxKind) -> Transaction {
        let unsigned: Vec<TxIn> = inputs
            .iter()
            .map(|u| TxIn {
                tx_out_id: u.tx_out_id.clone(),
                tx_out_index: u.tx_out_index,
                signature: String::new(),
            })
            .collect();
        let mut tx = Transaction { id: String::new(), tx_ins: unsigned, tx_outs, kind };
        tx.id = get_transaction_id(&tx);
        for tx_in in &mut tx.tx_ins {
            tx_in.signature = sign_message(&self.private_key, &tx.id);
        }
        tx
    }

    // ----- ordinary transfer (any asset; fee always in COIN) -----

    pub fn create_transaction(
        &self,
        receiver_address: &str,
        amount: u64,
        unspent_tx_outs: &[UnspentTxOut],
        mempool: &Mempool,
        fee: u64,
        asset_id: Asset,
    ) -> Option<Transaction> {
        if !is_valid_address(receiver_address) || amount == 0 {
            return None;
        }
        let spent = Self::pending_spent(mempool);
        let mut inputs = Vec::new();
        let mut tx_outs = vec![TxOut::new(receiver_address, amount, asset_id)];

        if asset_id == Asset::Coin {
            let (picked, gathered) = self.select(unspent_tx_outs, Asset::Coin, amount + fee, &spent)?;
            inputs.extend(picked);
            let change = gathered - amount - fee;
            if change > 0 {
                tx_outs.push(TxOut::new(&self.address, change, Asset::Coin));
            }
        } else {
            let (picked, gathered) = self.select(unspent_tx_outs, asset_id, amount, &spent)?;
            inputs.extend(picked);
            let change = gathered - amount;
            if change > 0 {
                tx_outs.push(TxOut::new(&self.address, change, asset_id));
            }
            if fee > 0 {
                let (coin_inputs, coin_gathered) =
                    self.select(unspent_tx_outs, Asset::Coin, fee, &spent)?;
                inputs.extend(coin_inputs);
                let coin_change = coin_gathered - fee;
                if coin_change > 0 {
                    tx_outs.push(TxOut::new(&self.address, coin_change, Asset::Coin));
                }
            }
        }
        Some(self.assemble(&inputs, tx_outs, TxKind::Transfer))
    }

    // ----- AMM: swap one asset for the other against the pool -----

    pub fn create_swap(
        &self,
        asset_in: Asset,
        amount_in: u64,
        unspent_tx_outs: &[UnspentTxOut],
        mempool: &Mempool,
        pool_state: &Pool,
        slippage_bps: u64,
    ) -> Option<Transaction> {
        if amount_in == 0 {
            return None;
        }
        let expected_out = get_swap_output(pool_state, asset_in, amount_in);
        if expected_out == 0 {
            return None; // no liquidity, or amount too small
        }
        let spent = Self::pending_spent(mempool);
        let (inputs, gathered) = self.select(unspent_tx_outs, asset_in, amount_in, &spent)?;
        let change = gathered - amount_in;
        let mut tx_outs = Vec::new();
        if change > 0 {
            tx_outs.push(TxOut::new(&self.address, change, asset_in));
        }
        let min_amount_out = expected_out * (10_000 - slippage_bps) / 10_000;
        Some(self.assemble(
            &inputs,
            tx_outs,
            TxKind::Swap { asset_in, amount_in, min_amount_out },
        ))
    }

    // ----- AMM: provide liquidity (deposit COIN + TOKEN in pool ratio) -----

    pub fn create_add_liquidity(
        &self,
        amount_token: u64,
        unspent_tx_outs: &[UnspentTxOut],
        mempool: &Mempool,
        pool_state: &Pool,
        initial_coin: Option<u64>,
    ) -> Option<Transaction> {
        if amount_token == 0 {
            return None;
        }
        let amount_coin = if pool_state.total_shares > 0 {
            (u128::from(amount_token) * u128::from(pool_state.reserve_coin)
                / u128::from(pool_state.reserve_token)) as u64
        } else {
            initial_coin.unwrap_or(0) // a new pool needs an explicit COIN side
        };
        if amount_coin == 0 {
            return None;
        }
        let spent = Self::pending_spent(mempool);
        let (coin_inputs, coin_gathered) =
            self.select(unspent_tx_outs, Asset::Coin, amount_coin, &spent)?;
        let (token_inputs, token_gathered) =
            self.select(unspent_tx_outs, Asset::Token, amount_token, &spent)?;
        let mut tx_outs = Vec::new();
        if coin_gathered > amount_coin {
            tx_outs.push(TxOut::new(&self.address, coin_gathered - amount_coin, Asset::Coin));
        }
        if token_gathered > amount_token {
            tx_outs.push(TxOut::new(&self.address, token_gathered - amount_token, Asset::Token));
        }
        let inputs: Vec<UnspentTxOut> =
            coin_inputs.into_iter().chain(token_inputs).collect();
        Some(self.assemble(&inputs, tx_outs, TxKind::AddLiquidity { amount_coin, amount_token }))
    }

    // ----- AMM: withdraw liquidity (burn shares for COIN + TOKEN) -----

    pub fn create_remove_liquidity(
        &self,
        shares: u64,
        unspent_tx_outs: &[UnspentTxOut],
        mempool: &Mempool,
    ) -> Option<Transaction> {
        if shares == 0 {
            return None;
        }
        // Authenticate + identify the sender with a COIN anchor returned in
        // full; the withdrawn COIN + TOKEN are appended by the protocol.
        let (inputs, tx_outs) = self.coin_anchor(unspent_tx_outs, mempool)?;
        Some(self.assemble(&inputs, tx_outs, TxKind::RemoveLiquidity { shares }))
    }

    // ----- order book: place and cancel limit orders -----

    pub fn create_place_order(
        &self,
        side: Side,
        price_milli: u64,
        amount: u64,
        unspent_tx_outs: &[UnspentTxOut],
        mempool: &Mempool,
    ) -> Option<Transaction> {
        if amount == 0 || price_milli == 0 {
            return None;
        }
        let spent = Self::pending_spent(mempool);
        let (inputs, mut tx_outs) = match side {
            Side::Buy => {
                let escrow = coin_escrow(amount, price_milli);
                let (inputs, gathered) =
                    self.select(unspent_tx_outs, Asset::Coin, escrow, &spent)?;
                let change = gathered - escrow;
                let mut outs = Vec::new();
                if change > 0 {
                    outs.push(TxOut::new(&self.address, change, Asset::Coin));
                }
                (inputs, outs)
            }
            Side::Sell => {
                let (inputs, gathered) =
                    self.select(unspent_tx_outs, Asset::Token, amount, &spent)?;
                let change = gathered - amount;
                let mut outs = Vec::new();
                if change > 0 {
                    outs.push(TxOut::new(&self.address, change, Asset::Token));
                }
                (inputs, outs)
            }
        };
        // The protocol requires at least authorised inputs; outputs may be
        // empty when the escrow consumes the inputs exactly.
        tx_outs.retain(|o| o.amount > 0);
        Some(self.assemble(&inputs, tx_outs, TxKind::PlaceOrder { side, price_milli, amount }))
    }

    pub fn create_cancel_order(
        &self,
        order_id: &str,
        book: &OrderBook,
        unspent_tx_outs: &[UnspentTxOut],
        mempool: &Mempool,
    ) -> Option<Transaction> {
        if book.find(order_id)?.owner != self.address {
            return None;
        }
        let (inputs, tx_outs) = self.coin_anchor(unspent_tx_outs, mempool)?;
        Some(self.assemble(&inputs, tx_outs, TxKind::CancelOrder { order_id: order_id.into() }))
    }

    // ----- god mode: mint new TOKEN (bounded by the fixed cap) -----

    pub fn create_issue(
        &self,
        amount: u64,
        unspent_tx_outs: &[UnspentTxOut],
        mempool: &Mempool,
    ) -> Option<Transaction> {
        if amount == 0 {
            return None;
        }
        let (inputs, mut tx_outs) = self.coin_anchor(unspent_tx_outs, mempool)?;
        tx_outs.push(TxOut::new(&self.address, amount, Asset::Token)); // the mint
        Some(self.assemble(&inputs, tx_outs, TxKind::Issue))
    }

    /// A COIN input returned to the sender in full — authenticates operations
    /// (issue, removeLiquidity, cancelOrder) whose real payout is
    /// protocol-derived.
    fn coin_anchor(
        &self,
        unspent_tx_outs: &[UnspentTxOut],
        mempool: &Mempool,
    ) -> Option<(Vec<UnspentTxOut>, Vec<TxOut>)> {
        let spent = Self::pending_spent(mempool);
        let (inputs, gathered) = self.select(unspent_tx_outs, Asset::Coin, 1, &spent)?;
        let tx_outs = vec![TxOut::new(&self.address, gathered, Asset::Coin)];
        Some((inputs, tx_outs))
    }
}

/// Test-only identities: build and sign transactions without touching disk.
pub struct Identity {
    pub private_key: String,
    pub address: String,
}

impl Identity {
    pub fn random() -> Identity {
        let private_key = generate_private_key();
        let address = public_key_from_private(&private_key).expect("fresh key is valid");
        Identity { private_key, address }
    }

    /// Assemble a transaction, compute its id, and sign every input.
    pub fn build_tx(
        &self,
        inputs: &[(&str, u64)],
        tx_outs: Vec<TxOut>,
        kind: TxKind,
    ) -> Transaction {
        let unsigned: Vec<TxIn> = inputs
            .iter()
            .map(|(id, index)| TxIn {
                tx_out_id: (*id).to_owned(),
                tx_out_index: *index,
                signature: String::new(),
            })
            .collect();
        let mut tx = Transaction { id: String::new(), tx_ins: unsigned, tx_outs, kind };
        tx.id = get_transaction_id(&tx);
        for tx_in in &mut tx.tx_ins {
            tx_in.signature = sign_message(&self.private_key, &tx.id);
        }
        tx
    }
}
