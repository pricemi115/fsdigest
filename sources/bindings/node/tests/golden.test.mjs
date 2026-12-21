// SPDX-License-Identifier: MIT OR Apache-2.0

/**
 * @file Runs every golden case from fixtures/golden through the Node binding.
 *
 * The goldens hold what grumptech-fs-hasher v1.1.2 produced, plus what
 * fsdigest must do where it deliberately differs. Each case runs for every
 * algorithm it lists, on the same scratch trees the golden tool used, and the
 * root digest, report entries, legacy CSV lines and duplicate groups must all
 * agree.
 */

import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { join } from 'node:path';
import { after, before, describe, test } from 'node:test';
import { removeTree } from '../../../tools/golden/lib/manifest.mjs';
import { fixturesDir, prepareWork, skipReason } from '../../../tools/golden/lib/work.mjs';

const { hash } = createRequire(import.meta.url)('../index.js');

const KIND_TAGS = { dir: 'D', file: 'F', batch: 'B' };

/**
 * Describes a node status in the goldens' wording.
 *
 * @param {{status: string, reason?: string}} entry - A result entry.
 * @returns {string} `ok`, `unreadable (reason)`, `cycle (ancestor)` and so on.
 */
function describeStatus(entry) {
    return entry.reason === undefined ? entry.status : `${entry.status} (${entry.reason})`;
}

/**
 * Tells whether a status meets an expectation from a golden file.
 *
 * @param {string} wanted - The expectation; a bare `unreadable` accepts any reason.
 * @param {{status: string, reason?: string}} entry - The actual entry.
 * @returns {boolean} True if they agree.
 */
function statusMatches(wanted, entry) {
    return describeStatus(entry) === wanted || (wanted === 'unreadable' && entry.status === 'unreadable');
}

const goldens = readdirSync(join(fixturesDir, 'golden'))
    .filter((name) => name.endsWith('.json'))
    .sort()
    .map((name) => ({ name: name.replace(/\.json$/, ''), doc: JSON.parse(readFileSync(join(fixturesDir, 'golden', name), 'utf8')) }));

/**
 * Looks up another case's expected digest.
 *
 * @param {string} caseName - The case.
 * @param {string} algorithm - The algorithm.
 * @returns {string | null} The digest, or null if there is none.
 */
function digestOf(caseName, algorithm) {
    return goldens.find((g) => g.name === caseName)?.doc.results?.[algorithm]?.digest ?? null;
}

describe('goldens', () => {
    let work;
    let previous;

    before(() => {
        work = prepareWork();
        previous = process.cwd();
        process.chdir(work);
    });

    after(() => {
        process.chdir(previous);
        removeTree(work);
    });

    test('there are goldens to run', () => {
        assert.ok(goldens.length >= 30, `found only ${goldens.length}`);
    });

    for (const { name, doc } of goldens) {
        const skip = skipReason(doc) ?? (doc.requires === 'symlinks' && process.platform === 'win32' ? 'symlink cases run on Unix only' : false);
        test(name, { skip }, async () => {
            const expect = doc.fsdigestExpect;
            const asBatch = doc.batch === true || doc.sources.length > 1;
            const paths = asBatch ? doc.sources : doc.sources[0];

            if (expect?.error === 'path not found') {
                await assert.rejects(hash(paths), /^Error: not_found: /);
                return;
            }
            if (expect?.error === 'unknown algorithm') {
                for (const algorithm of Object.keys(doc.results)) {
                    await assert.rejects(hash(paths, { algorithm }), /^Error: usage: /);
                }
                return;
            }

            for (const [algorithm, wanted] of Object.entries(doc.results)) {
                const label = `${name}/${algorithm}`;
                const result = await hash(paths, { algorithm, duplicates: true });

                if (wanted.v1 === 'os-dependent') {
                    if (expect?.digestEqualsCase) {
                        assert.equal(result.rootDigest ?? null, digestOf(expect.digestEqualsCase, algorithm), label);
                    }
                } else {
                    assert.equal(result.rootDigest ?? null, wanted.digest ?? null, `${label}: root digest`);
                    const inReport = result.entries.filter((e) => e.legacyCsv !== undefined);
                    assert.deepEqual(
                        inReport.map((e) => [KIND_TAGS[e.kind], e.depth, e.path, e.digest ?? null]),
                        wanted.entries.map((e) => [e.type, e.depth, e.path, e.digest ?? null]),
                        `${label}: entries`,
                    );
                    assert.deepEqual(
                        inReport.map((e) => e.legacyCsv.replace(/\n$/, '')),
                        wanted.entries.map((e) => `(${e.type});>${' '.repeat(e.depth)}${e.path};${e.digest ?? 'undefined'}`),
                        `${label}: legacy CSV lines`,
                    );
                    const groups = (Array.isArray(wanted.duplicates) ? wanted.duplicates : []).filter((g) => g.digest != null);
                    assert.deepEqual(
                        result.duplicates.map((g) => ({ digest: g.digest, paths: g.paths })),
                        groups.map((g) => ({ digest: g.digest, paths: g.paths })),
                        `${label}: duplicates`,
                    );
                }

                for (const [path, status] of Object.entries(expect?.statuses ?? {})) {
                    const entry = result.entries.find((e) => e.path === path);
                    assert.ok(entry, `${label}: no node at ${path}`);
                    assert.ok(statusMatches(status, entry), `${label}: ${path} is ${describeStatus(entry)}, expected ${status}`);
                }
            }
        });
    }
});
