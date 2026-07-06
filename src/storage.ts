import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname } from 'node:path';
import type { Block } from './block.ts';

// Persistence for the block log. The chain is the single source of truth — all
// derived state (UTXO set, AMM pool, LP shares) is rebuilt by replaying it — so
// persistence only needs to save the blocks. We NEVER trust the file: on load
// the chain is handed to the normal full-validation path, exactly as if a peer
// had sent it. A corrupt or tampered file simply fails to load and we start
// from genesis.

export const saveChain = (path: string, blocks: readonly Block[]): void => {
  try {
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, JSON.stringify(blocks));
  } catch (error) {
    console.log(`storage: failed to save chain: ${String(error)}`);
  }
};

// Returns the parsed blocks (as plain objects — the validation path reads them
// structurally and rebuilds all class instances), or null if absent/unreadable.
export const loadChain = (path: string): Block[] | null => {
  try {
    const parsed = JSON.parse(readFileSync(path, 'utf8')) as unknown;
    if (!Array.isArray(parsed) || parsed.length === 0) return null;
    return parsed as Block[];
  } catch {
    return null; // no file yet, or unreadable — start fresh
  }
};
