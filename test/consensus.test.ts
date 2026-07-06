import assert from 'node:assert/strict';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { Block } from '../src/block.ts';
import { isBlockStakingValid } from '../src/pos.ts';
import { loadChain, saveChain } from '../src/storage.ts';

test('staking validity is deterministic', () => {
  const a = isBlockStakingValid('abc', 'addr', 1000, 10, 5);
  const b = isBlockStakingValid('abc', 'addr', 1000, 10, 5);
  assert.equal(a, b);
});

test('invalid difficulty never wins', () => {
  assert.equal(isBlockStakingValid('abc', 'addr', 1000, 1_000_000, 0), false);
  assert.equal(isBlockStakingValid('abc', 'addr', 1000, 1_000_000, -1), false);
});

test('more stake wins more often (proportional lottery)', () => {
  const difficulty = 50000;
  let richWins = 0;
  let poorWins = 0;
  for (let t = 0; t < 3000; t++) {
    if (isBlockStakingValid('root', 'rich', t, 1000, difficulty)) richWins++;
    if (isBlockStakingValid('root', 'poor', t, 0, difficulty)) poorWins++;
  }
  assert.ok(richWins > poorWins, `rich (${richWins}) should out-win poor (${poorWins})`);
});

test('chain save/load is a faithful round trip', () => {
  const dir = mkdtempSync(join(tmpdir(), 'nc-'));
  const path = join(dir, 'chain.json');
  try {
    const blocks = [
      new Block(0, 'h0', '', 1465154705, [], 1, 0, 'genesis'),
      new Block(1, 'h1', 'h0', 1465154715, [], 1, 0, 'someminter'),
    ];
    saveChain(path, blocks);
    const loaded = loadChain(path);
    assert.ok(loaded !== null);
    assert.equal(JSON.stringify(loaded), JSON.stringify(blocks));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('loading a missing file returns null (start fresh)', () => {
  assert.equal(loadChain('/does/not/exist/chain.json'), null);
});
