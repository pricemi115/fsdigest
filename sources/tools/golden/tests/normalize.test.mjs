// SPDX-License-Identifier: MIT OR Apache-2.0

/**
 * @file Tests for report parsing and canonical ordering.
 */

import assert from 'node:assert/strict';
import { test } from 'node:test';
import { canonicalOrder, formatReport, groupDuplicates, orderV1Duplicates, parseReport } from '../lib/normalize.mjs';

/**
 * Builds an entry for ordering tests.
 *
 * @param {string} type - `D`, `F` or `B`.
 * @param {number} depth - Nesting depth.
 * @param {string} path - Entry path.
 * @param {string|null} digest - Digest or null.
 * @returns {{type: string, depth: number, path: string, digest: string|null}} The entry.
 */
const e = (type, depth, path, digest = null) => ({ type, depth, path, digest });

test('parseReport reads type, depth, path and digest', () => {
    const csv = '(D);>root;AB\n(D);> root/sub dir;CD\n(F);>  root/sub dir/a b.txt;EF\n';
    assert.deepEqual(parseReport(csv), [
        e('D', 0, 'root', 'AB'),
        e('D', 1, 'root/sub dir', 'CD'),
        e('F', 2, 'root/sub dir/a b.txt', 'EF'),
    ]);
});

test('formatReport writes the exact v1 line format and inverts parseReport', () => {
    const csv = '(B);>a,b;AB\n(D);> root dir;undefined\n(F);>   root dir/x y.txt;EF\n';
    assert.equal(formatReport(parseReport(csv)), csv);
    assert.equal(formatReport([e('F', 0, 'f', null)]), '(F);>f;undefined\n');
    assert.equal(formatReport([]), '');
});

test('parseReport maps the word undefined to null', () => {
    assert.equal(parseReport('(D);>empty;undefined\n')[0].digest, null);
});

test('parseReport accepts an empty report and rejects a malformed line', () => {
    assert.deepEqual(parseReport(''), []);
    assert.throws(() => parseReport('garbage\n'), /unparseable/);
    assert.throws(() => parseReport('(X);>a;b\n'), /unparseable/);
});

test('canonicalOrder puts folders first, then files, each by name bytes', () => {
    const v1 = [
        e('D', 0, 'r'),
        e('F', 1, 'r/z.txt'),
        e('D', 1, 'r/b'),
        e('F', 2, 'r/b/y'),
        e('F', 2, 'r/b/x'),
        e('D', 1, 'r/a'),
        e('F', 1, 'r/a.txt'),
    ];
    assert.deepEqual(canonicalOrder(v1).map((entry) => entry.path), [
        'r', 'r/a', 'r/b', 'r/b/x', 'r/b/y', 'r/a.txt', 'r/z.txt',
    ]);
});

test('canonicalOrder compares UTF-8 bytes, not locale order', () => {
    const names = ['b', 'A', 'é', 'a', 'Z', '日'];
    const v1 = [e('D', 0, 'r'), ...names.map((name) => e('F', 1, `r/${name}`))];
    const sorted = canonicalOrder(v1).slice(1).map((entry) => entry.path.slice(2));
    assert.deepEqual(sorted, ['A', 'Z', 'a', 'b', 'é', '日']);
});

test('canonicalOrder does not sort batch elements by name', () => {
    const v1 = [
        e('B', 0, 'z.txt,a-dir,m.txt'),
        e('F', 1, 'z.txt'),
        e('D', 1, 'a-dir'),
        e('F', 2, 'a-dir/two'),
        e('F', 2, 'a-dir/one'),
        e('F', 1, 'm.txt'),
    ];
    assert.deepEqual(canonicalOrder(v1).map((entry) => entry.path), [
        'z.txt,a-dir,m.txt', 'z.txt', 'a-dir', 'a-dir/one', 'a-dir/two', 'm.txt',
    ]);
});

test('canonicalOrder handles a single entry and no entries', () => {
    assert.deepEqual(canonicalOrder([e('F', 0, 'f', 'AA')]), [e('F', 0, 'f', 'AA')]);
    assert.deepEqual(canonicalOrder([]), []);
});

test('canonicalOrder does not change which entries exist', () => {
    const v1 = [e('D', 0, 'r'), e('F', 1, 'r/b'), e('F', 1, 'r/a'), e('D', 1, 'r/d'), e('F', 2, 'r/d/c')];
    assert.deepEqual(canonicalOrder(v1).map((x) => x.path).sort(), v1.map((x) => x.path).sort());
});

test('groupDuplicates keeps groups of two or more, including the null digest', () => {
    const entries = [e('D', 0, 'r', 'AA'), e('F', 1, 'r/x', 'AA'), e('F', 1, 'r/y', 'BB'), e('D', 1, 'r/e1'), e('D', 1, 'r/e2')];
    assert.deepEqual(groupDuplicates(entries), [
        { digest: 'AA', paths: ['r', 'r/x'] },
        { digest: null, paths: ['r/e1', 'r/e2'] },
    ]);
});

test('orderV1Duplicates sorts paths and groups by canonical position', () => {
    const canonical = [e('D', 0, 'r', 'AA'), e('D', 1, 'r/a', 'BB'), e('F', 2, 'r/a/f', 'BB'), e('F', 1, 'r/z', 'AA')];
    const v1 = [['BB', ['r/a/f', 'r/a']], ['AA', ['r/z', 'r']]];
    assert.deepEqual(orderV1Duplicates(v1, canonical), [
        { digest: 'AA', paths: ['r', 'r/z'] },
        { digest: 'BB', paths: ['r/a', 'r/a/f'] },
    ]);
});

test('orderV1Duplicates turns an undefined digest key into null', () => {
    const canonical = [e('D', 0, 'r'), e('D', 1, 'r/a')];
    assert.deepEqual(orderV1Duplicates([[undefined, ['r/a', 'r']]], canonical), [
        { digest: null, paths: ['r', 'r/a'] },
    ]);
});
