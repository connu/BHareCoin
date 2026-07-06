//! Monetary policy lives in one place so every node agrees on it exactly — a
//! disagreement here would be a chain split. This is the synthetic economy's
//! "central bank charter": a fixed, transparent, algorithmic money supply.

pub const INITIAL_BLOCK_REWARD: u64 = 50;

/// Blocks between reward halvings. Deliberately small (Bitcoin's is 210,000)
/// so you can actually WATCH the supply curve bend during a session.
pub const HALVING_INTERVAL: u64 = 50;

/// The block subsidy: newly minted coins paid to the minter. Halves every
/// interval, so the total money supply approaches a hard cap — disinflation by
/// arithmetic, not by decree.
pub fn get_block_reward(block_index: u64) -> u64 {
    if block_index == 0 {
        return 0; // genesis mints nothing
    }
    let halvings = (block_index - 1) / HALVING_INTERVAL;
    if halvings >= 64 {
        return 0;
    }
    INITIAL_BLOCK_REWARD >> halvings
}

/// Total coins minted by subsidy after reaching a given height. Fees don't
/// appear here: a fee moves existing coins to the minter, it never creates any.
pub fn get_cumulative_reward(height: u64) -> u64 {
    (1..=height).map(get_block_reward).sum()
}

/// Blocks until the next halving, for the UI countdown.
pub fn blocks_until_next_halving(block_index: u64) -> u64 {
    if block_index == 0 {
        return HALVING_INTERVAL;
    }
    let next = ((block_index - 1) / HALVING_INTERVAL + 1) * HALVING_INTERVAL + 1;
    next.saturating_sub(block_index + 1)
}

/// The asymptotic hard cap: sum the subsidy across every halving era until it
/// rounds to zero. Bitcoin's equivalent is the famous "21 million".
pub fn get_max_supply() -> u64 {
    (0..64)
        .map(|era| (INITIAL_BLOCK_REWARD >> era) * HALVING_INTERVAL)
        .take_while(|&reward| reward > 0)
        .sum()
}
