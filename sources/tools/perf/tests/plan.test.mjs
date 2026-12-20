// SPDX-License-Identifier: MIT OR Apache-2.0

import assert from 'node:assert/strict';
import { test } from 'node:test';
import { lcg, median, planFiles } from '../lib/plan.mjs';

test('the generator is deterministic and stays in [0, 1)', () => {
    const a = lcg(7);
    const b = lcg(7);
    for (let i = 0; i < 100; i++) {
        const value = a();
        assert.equal(value, b());
        assert.ok(value >= 0 && value < 1);
    }
    assert.notEqual(lcg(1)(), lcg(2)());
});

test('a plan has the requested count and exact total, and is repeatable', () => {
    const plan = planFiles({ files: 5000, bytes: 20_000_000 });
    assert.equal(plan.length, 5000);
    assert.equal(plan.reduce((sum, file) => sum + file.size, 0), 20_000_000);
    assert.ok(plan.every((file) => Number.isInteger(file.size) && file.size >= 1));
    assert.deepEqual(plan, planFiles({ files: 5000, bytes: 20_000_000 }));
    assert.notDeepEqual(plan, planFiles({ files: 5000, bytes: 20_000_000, seed: 2 }));
});

test('paths are unique, nested three levels, and at most perFolder to a folder', () => {
    const plan = planFiles({ files: 1000, bytes: 1_000_000, perFolder: 50 });
    assert.equal(new Set(plan.map((file) => file.path)).size, 1000);
    const perFolder = new Map();
    for (const { path } of plan) {
        const parts = path.split('/');
        assert.equal(parts.length, 4);
        const folder = parts.slice(0, 3).join('/');
        perFolder.set(folder, (perFolder.get(folder) ?? 0) + 1);
    }
    assert.ok([...perFolder.values()].every((count) => count <= 50));
});

test('a few large files hold most of the bytes', () => {
    const plan = planFiles({ files: 50_000, bytes: 2_000_000_000 });
    const sizes = plan.map((file) => file.size).sort((a, b) => b - a);
    const top = sizes.slice(0, 250).reduce((sum, size) => sum + size, 0);
    assert.ok(top > 1_000_000_000, `top 250 files hold only ${top}`);
});

test('too few bytes is refused', () => {
    assert.throws(() => planFiles({ files: 10, bytes: 5 }), RangeError);
});

test('median handles odd, even and empty lists', () => {
    assert.equal(median([3, 1, 2]), 2);
    assert.equal(median([4, 1, 3, 2]), 2.5);
    assert.throws(() => median([]), RangeError);
});
