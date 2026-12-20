// SPDX-License-Identifier: MIT OR Apache-2.0

/**
 * @file Tests for the test-tree manifest parser and builder.
 */

import assert from 'node:assert/strict';
import { existsSync, lstatSync, mkdtempSync, readFileSync, readlinkSync, statSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { buildTrees, lcgBytes, parseManifest, removeTree } from '../lib/manifest.mjs';

/**
 * Reference implementation of the byte generator using BigInt, so the test
 * does not share arithmetic tricks with the code under test.
 *
 * @param {number} size - Number of bytes.
 * @param {number} seed - Initial state.
 * @returns {number[]} The bytes.
 */
function referenceBytes(size, seed) {
    const out = [];
    let x = BigInt(seed);
    for (let i = 0; i < size; i += 1) {
        x = (x * 1664525n + 1013904223n) % 4294967296n;
        out.push(Number(x >> 24n));
    }
    return out;
}

test('lcgBytes matches an independent BigInt implementation', () => {
    assert.deepEqual([...lcgBytes(64, 1)], referenceBytes(64, 1));
    assert.deepEqual([...lcgBytes(64, 7)], referenceBytes(64, 7));
});

test('lcgBytes first byte for seed 1 is 60, computed by hand', () => {
    assert.equal(lcgBytes(1, 1)[0], 60);
});

test('lcgBytes is deterministic and sized exactly', () => {
    assert.equal(lcgBytes(1060921, 7).length, 1060921);
    assert.ok(lcgBytes(1000, 7).equals(lcgBytes(1000, 7)));
    assert.ok(!lcgBytes(1000, 7).equals(lcgBytes(1000, 8)));
    assert.equal(lcgBytes(0, 7).length, 0);
});

test('parseManifest reads every operation and skips comments and blanks', () => {
    const ops = parseManifest([
        '# comment',
        '',
        'dir a/empty',
        'file a/f.txt text one\\ntwo\\\\n',
        'file a/g.bin gen 4 1',
        'symlink a/l f.txt',
        'chmod a/f.txt 640',
    ].join('\n'));
    assert.equal(ops.length, 5);
    assert.deepEqual(ops[0], { op: 'dir', path: 'a/empty' });
    assert.equal(ops[1].data.toString(), 'one\ntwo\\n');
    assert.equal(ops[2].data.length, 4);
    assert.deepEqual(ops[3], { op: 'symlink', path: 'a/l', target: 'f.txt' });
    assert.deepEqual(ops[4], { op: 'chmod', path: 'a/f.txt', mode: 0o640 });
});

test('parseManifest keeps spaces inside text content', () => {
    const [op] = parseManifest('file x.txt text two  spaces here');
    assert.equal(op.data.toString(), 'two  spaces here');
});

test('parseManifest rejects malformed lines with the line number', () => {
    const bad = [
        ['bogus x', /line 1/],
        ['dir ../escape', /line 1.*unsafe/],
        ['dir /absolute', /unsafe/],
        ['file x.txt text bad\\q', /unsupported escape/],
        ['file x.bin gen 10', /cannot parse/],
        ['file x.bin gen ten 1', /size must be/],
        ['chmod x 999', /cannot parse/],
        ['symlink only-path', /cannot parse/],
        ['dir a b', /cannot parse/],
    ];
    for (const [text, pattern] of bad) {
        assert.throws(() => parseManifest(`\n${text}`.replace(/^\n/, '')), pattern, text);
    }
    assert.throws(() => parseManifest('dir ok\nbogus x'), /line 2/);
});

test('buildTrees creates folders, files, links and permissions, and removeTree cleans up', () => {
    const dest = mkdtempSync(join(tmpdir(), 'fsdigest-manifest-test-'));
    try {
        buildTrees(parseManifest([
            'dir empty/inner',
            'file deep/er/f.txt text hello',
            'file big.bin gen 5000 3',
            'file locked.txt text secret',
            'symlink link deep/er/f.txt',
            'symlink dangling nowhere',
            'chmod locked.txt 000',
        ].join('\n')), dest);

        assert.ok(statSync(join(dest, 'empty', 'inner')).isDirectory());
        assert.equal(readFileSync(join(dest, 'deep', 'er', 'f.txt'), 'utf8'), 'hello');
        assert.equal(statSync(join(dest, 'big.bin')).size, 5000);
        assert.ok(lstatSync(join(dest, 'link')).isSymbolicLink());
        assert.equal(readlinkSync(join(dest, 'link')), 'deep/er/f.txt');
        assert.ok(lstatSync(join(dest, 'dangling')).isSymbolicLink());
        assert.equal(statSync(join(dest, 'locked.txt')).mode & 0o777, 0);
    } finally {
        removeTree(dest);
    }
    assert.equal(existsSync(dest), false);
});
