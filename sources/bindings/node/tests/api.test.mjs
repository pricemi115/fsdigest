// SPDX-License-Identifier: MIT OR Apache-2.0

/**
 * @file Tests the shape and behavior of the binding's own API.
 */

import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, before, test } from 'node:test';

const { hash, version } = createRequire(import.meta.url)('../index.js');

/** Digest of the five bytes "hello" under SHA-256. */
const HELLO_SHA256 = '2CF24DBA5FB0A30E26E83B2AC5B9E29E1B161E5C1FA7425E73043362938B9824';

let dir;

before(() => {
    dir = mkdtempSync(join(tmpdir(), 'fsdigest-node-'));
    writeFileSync(join(dir, 'a.txt'), 'hello');
    writeFileSync(join(dir, 'b.txt'), 'hello');
    mkdirSync(join(dir, 'sub'));
    writeFileSync(join(dir, 'sub', 'c.txt'), 'hello');
});

after(() => {
    rmSync(dir, { recursive: true, force: true });
});

test('version is the library version', () => {
    assert.match(version(), /^\d+\.\d+\.\d+$/);
});

test('hash returns a promise for the whole result', async () => {
    const pending = hash(dir);
    assert.ok(pending instanceof Promise);
    const result = await pending;
    assert.equal(result.algorithm, 'sha256');
    assert.equal(result.entries[0].kind, 'dir');
    assert.equal(result.entries[0].depth, 0);
    assert.deepEqual(result.totals, { files: 3, dirs: 2, bytes: 15, unreadable: 0 });
    assert.equal(typeof result.elapsedMs, 'number');
});

test('file entries carry the digest of their bytes', async () => {
    const result = await hash(join(dir, 'a.txt'));
    assert.equal(result.rootDigest, HELLO_SHA256);
    assert.equal(result.entries.length, 1);
    assert.equal(result.entries[0].kind, 'file');
    assert.equal(result.entries[0].size, 5);
    assert.equal(result.entries[0].status, 'ok');
    assert.equal(result.entries[0].reason, undefined);
});

test('duplicates are present only when asked for', async () => {
    assert.equal((await hash(dir)).duplicates, undefined);
    const groups = (await hash(dir, { duplicates: true })).duplicates;
    const shared = groups.find((g) => g.digest === HELLO_SHA256);
    assert.equal(shared.paths.length, 4);
    assert.equal(shared.passthrough, false);
    assert.ok(shared.paths.includes(join(dir, 'sub').replaceAll('\\', '/')));
});

test('a string is a single path and an array is a batch, even of one', async () => {
    const single = await hash(join(dir, 'a.txt'));
    const batch = await hash([join(dir, 'a.txt')]);
    assert.equal(single.entries[0].kind, 'file');
    assert.equal(batch.entries[0].kind, 'batch');
    assert.equal(batch.rootDigest, single.rootDigest);
});

test('algorithm names are case-insensitive and reported in lowercase', async () => {
    const result = await hash(join(dir, 'a.txt'), { algorithm: 'MD5' });
    assert.equal(result.algorithm, 'md5');
    assert.equal(result.rootDigest, '5D41402ABC4B2A76B9719D911017C592');
});

test('errors reject with a stable code at the start of the message', async () => {
    await assert.rejects(hash(join(dir, 'missing')), /^Error: not_found: /);
    await assert.rejects(hash([join(dir, 'missing-1'), dir, join(dir, 'missing-2')]), /^Error: not_found: .*missing-1.*missing-2/);
    await assert.rejects(hash(dir, { algorithm: 'crc32' }), /^Error: usage: unknown algorithm/);
    await assert.rejects(hash([]), /^Error: usage: /);
    await assert.rejects(hash(dir, { maxNodes: 2 }), /^Error: too_large: more than 2 files and folders/);
    await assert.rejects(hash(dir, { maxNodes: -1 }), /^Error: usage: maxNodes/);
    await assert.rejects(hash(dir, { maxNodes: 1.5 }), /^Error: usage: maxNodes/);
});

test('maxNodes 0 lifts the limit and the limit counts every node', async () => {
    assert.ok((await hash(dir, { maxNodes: 0 })).entries.length >= 5);
    assert.ok((await hash(dir, { maxNodes: 5 })).entries.length === 5);
    await assert.rejects(hash(dir, { maxNodes: 4 }), /too_large/);
});

test('many calls at once all resolve', async () => {
    const results = await Promise.all(Array.from({ length: 20 }, () => hash(dir)));
    assert.equal(new Set(results.map((r) => r.rootDigest)).size, 1);
});

test('names are reported raw, control characters included', { skip: process.platform === 'win32' }, async () => {
    const odd = join(dir, 'odd');
    mkdirSync(odd);
    writeFileSync(join(odd, 'red\u001b[31mx'), 'z');
    const result = await hash(odd);
    assert.ok(result.entries.some((e) => e.path.includes('\u001b')));
});

test('an already-aborted signal rejects with an AbortError', async () => {
    const controller = new AbortController();
    controller.abort();
    await assert.rejects(hash(dir, undefined, controller.signal), { name: 'AbortError' });
});

test('a signal that never fires changes nothing', async () => {
    const result = await hash(join(dir, 'a.txt'), undefined, new AbortController().signal);
    assert.equal(result.rootDigest, HELLO_SHA256);
});

test('arguments and options of the wrong type throw before a promise exists', () => {
    assert.throws(() => hash(42), { code: 'InvalidArg' });
    assert.throws(() => hash(), { code: 'InvalidArg' });
    assert.throws(() => hash(dir, { algorithm: 5 }), { code: 'StringExpected' });
    assert.throws(() => hash(dir, { maxNodes: 'many' }), { code: 'NumberExpected' });
});
