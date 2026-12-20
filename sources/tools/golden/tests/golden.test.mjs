// SPDX-License-Identifier: MIT OR Apache-2.0

/**
 * @file Checks the committed golden files against an independent oracle.
 *
 * The oracle (lib/spec-oracle.mjs) implements the legacy digest rules straight
 * from the files on disk. For every case and algorithm where v1 produced a
 * stable answer, the oracle must agree with the golden on the root digest and
 * on every report entry. Disagreement means the rules as understood, a golden or the oracle
 * is wrong.
 */

import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { after, before, test } from 'node:test';
import { ALGORITHMS, CASES } from '../cases.mjs';
import { removeTree } from '../lib/manifest.mjs';
import { groupDuplicates } from '../lib/normalize.mjs';
import { compute } from '../lib/spec-oracle.mjs';
import { fixturesDir, prepareWork, skipReason } from '../lib/work.mjs';

const goldenDir = join(fixturesDir, 'golden');
let work;

before(() => {
    work = prepareWork();
});

after(() => {
    removeTree(work);
});

/**
 * Loads one golden file.
 *
 * @param {string} name - Case name.
 * @returns {object} The parsed golden document.
 * @throws {Error} If the file is missing or not valid JSON.
 */
function loadGolden(name) {
    return JSON.parse(readFileSync(join(goldenDir, `${name}.json`), 'utf8'));
}

test('there is exactly one golden file per case', () => {
    const files = readdirSync(goldenDir).filter((name) => name.endsWith('.json')).sort();
    const skippedHere = CASES.filter((testCase) => skipReason(testCase) !== null).map((testCase) => testCase.name);
    const expected = CASES.map((testCase) => `${testCase.name}.json`).sort();
    assert.deepEqual(files, expected, `skipped on this machine: ${skippedHere.join(', ') || 'none'}`);
});

test('every golden records the v1 release it came from', () => {
    for (const testCase of CASES) {
        const golden = loadGolden(testCase.name);
        assert.equal(golden.schema, 1, testCase.name);
        assert.equal(golden.case, testCase.name);
        assert.equal(golden.v1.version, '1.1.2', testCase.name);
        assert.match(golden.v1.commit, /^[0-9a-f]{40}$/, testCase.name);
        assert.deepEqual(golden.sources, testCase.sources, testCase.name);
    }
});

for (const testCase of CASES) {
    const reason = skipReason(testCase);
    const stable = !testCase.volatile && testCase.fsdigestExpect?.error === undefined;
    test(`oracle agrees with the golden for ${testCase.name}`, { skip: reason ?? !stable }, () => {
        const golden = loadGolden(testCase.name);
        for (const algorithm of testCase.algorithms ?? ALGORITHMS) {
            const expected = golden.results[algorithm];
            const actual = compute(algorithm, testCase.sources, testCase.batch === true, work);
            assert.equal(actual.digest, expected.digest, `${testCase.name} ${algorithm}: root digest`);
            assert.deepEqual(actual.entries, expected.entries, `${testCase.name} ${algorithm}: entries`);
        }
    });
}

test('link-cycle, once the cycle is cut, equals the same tree without the link', { skip: skipReason({ requires: 'symlinks' }) ?? false }, () => {
    const baseline = loadGolden('link-cycle-baseline');
    for (const algorithm of ALGORITHMS) {
        const actual = compute(algorithm, ['link-cycle'], false, work);
        assert.equal(actual.digest, baseline.results[algorithm].digest, algorithm);
    }
});

test('every settled golden is self-consistent: duplicates are the grouping of entries', () => {
    for (const testCase of CASES) {
        if (testCase.volatile) {
            continue;
        }
        const golden = loadGolden(testCase.name);
        for (const [algorithm, result] of Object.entries(golden.results)) {
            if (result.duplicates === 'hang' || result.entries === 'hang') {
                continue;
            }
            assert.deepEqual(result.duplicates, groupDuplicates(result.entries), `${testCase.name} ${algorithm}`);
            assert.equal(result.build, testCase.expectedHangs?.includes('build') ? 'hang' : true, `${testCase.name} ${algorithm}`);
        }
    }
});

test('v1 behaviors that fsdigest deliberately changes are recorded as such', () => {
    const missing = loadGolden('error-missing-path').results.sha256;
    assert.equal(missing.build, 'hang');
    const bad = loadGolden('error-bad-algorithm').results.bogus;
    assert.equal(bad.digest, null);
    assert.equal(bad.unhandled.length, 3, 'one rejection per folder of dup-content, root included');
    assert.equal(loadGolden('sample-file').results.sha256.duplicates, 'hang');
    assert.equal(loadGolden('empty-file').results.sha256.duplicates, 'hang');
});
