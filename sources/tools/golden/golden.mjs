#!/usr/bin/env node
// SPDX-License-Identifier: MIT OR Apache-2.0

/**
 * @file Generates the golden digests by running grumptech-fs-hasher v1.1.2.
 *
 * Usage:
 *   node golden.mjs [--v1 <checkout>] [--out <dir>] [--only <case>] [--check]
 *
 * The committed trees and the manifest trees are placed in one scratch folder,
 * v1 is run over every case and algorithm in its own child process, and the
 * results are written as `<case>.json` files. With `--check` nothing is
 * written; the run exits 1 if any golden file differs from what v1 now
 * produces. Goldens are regenerated only on purpose, and the output holds no
 * dates or machine paths, so reruns are byte-identical.
 */

import { execFileSync, spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, readdirSync, statSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { ALGORITHMS, CASES } from './cases.mjs';
import { removeTree } from './lib/manifest.mjs';
import { canonicalOrder, formatReport, groupDuplicates, orderV1Duplicates, parseReport } from './lib/normalize.mjs';
import { fixturesDir, prepareWork, skipReason } from './lib/work.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const RUNNER = join(here, 'lib', 'v1-runner.mjs');
const CALL_TIMEOUT_MS = 4000;
const PROCESS_TIMEOUT_MS = 90000;
const EXPECTED_V1_VERSION = '1.1.2';

/**
 * Parses command-line arguments.
 *
 * @param {string[]} argv - Arguments after the script name.
 * @returns {{v1: string, out: string, only: string|null, check: boolean}} Options with defaults applied.
 * @throws {Error} On an unknown option or a missing option value.
 */
function parseArgs(argv) {
    const options = {
        v1: resolve(here, '..', '..', '..', '..', 'grumptech-fs-hasher'),
        out: join(fixturesDir, 'golden'),
        only: null,
        check: false,
    };
    for (let i = 0; i < argv.length; i += 1) {
        const arg = argv[i];
        if (arg === '--check') {
            options.check = true;
        } else if (arg === '--v1' || arg === '--out' || arg === '--only') {
            const value = argv[i + 1];
            if (value === undefined) {
                throw new Error(`${arg} needs a value`);
            }
            options[arg.slice(2)] = arg === '--only' ? value : resolve(value);
            i += 1;
        } else {
            throw new Error(`unknown option ${arg}`);
        }
    }
    return options;
}

/**
 * Runs git in a folder and returns trimmed output.
 *
 * @param {string[]} args - Arguments to git.
 * @param {string} cwd - Folder to run in.
 * @returns {string} Standard output without surrounding whitespace.
 * @throws {Error} If git exits non-zero.
 */
function git(args, cwd) {
    return execFileSync('git', args, { cwd, encoding: 'utf8' }).trim();
}

/**
 * Confirms the v1 checkout is exactly release 1.1.2 and usable.
 *
 * @param {string} v1Path - Path of the grumptech-fs-hasher checkout.
 * @returns {{version: string, commit: string}} The verified version and commit hash.
 * @throws {Error} If the version, tag, working tree or built `dist/` is wrong.
 */
function verifyV1(v1Path) {
    const version = JSON.parse(readFileSync(join(v1Path, 'package.json'), 'utf8')).version;
    if (version !== EXPECTED_V1_VERSION) {
        throw new Error(`v1 checkout is version ${version}, expected ${EXPECTED_V1_VERSION}`);
    }
    const tag = git(['describe', '--tags', '--exact-match'], v1Path);
    if (tag !== `v${EXPECTED_V1_VERSION}`) {
        throw new Error(`v1 checkout is at tag ${tag}, expected v${EXPECTED_V1_VERSION}`);
    }
    if (git(['status', '--porcelain'], v1Path) !== '') {
        throw new Error('v1 checkout has uncommitted changes');
    }
    const dist = join(v1Path, 'dist', 'grumptech-fs-hasher.js');
    if (!existsSync(dist)) {
        throw new Error('v1 dist/grumptech-fs-hasher.js is missing; build v1 first');
    }
    const newestSource = Math.max(...readdirSync(join(v1Path, 'src'))
        .filter((name) => name.endsWith('.mjs'))
        .map((name) => statSync(join(v1Path, 'src', name)).mtimeMs));
    if (newestSource > statSync(dist).mtimeMs) {
        throw new Error('v1 dist/ is older than src/; rebuild v1 first');
    }
    return { version, commit: git(['rev-parse', 'HEAD'], v1Path) };
}

/**
 * Converts one v1 call outcome into its golden form.
 *
 * @param {{ok?: unknown, hang?: boolean, error?: string}} call - Outcome from the runner.
 * @param {(value: unknown) => unknown} convert - Maps a successful value.
 * @returns {unknown} The converted value, the string `"hang"`, or `{error}`.
 */
function flatten(call, convert) {
    if (call.hang) {
        return 'hang';
    }
    if (call.error !== undefined) {
        return { error: call.error };
    }
    return convert(call.ok);
}

/**
 * Runs v1 for one case and algorithm, in a child process.
 *
 * @param {import('./cases.mjs').GoldenCase} testCase - The case.
 * @param {string} algorithm - Algorithm name to pass to v1.
 * @param {string} work - Scratch folder holding the trees.
 * @param {string} v1Path - The v1 checkout.
 * @returns {object} The golden result for this algorithm.
 */
function runOne(testCase, algorithm, work, v1Path) {
    const sources = testCase.sources.length === 1 && !testCase.batch ? testCase.sources[0] : testCase.sources;
    const child = spawnSync(process.execPath, [RUNNER, JSON.stringify({ v1Path, sources, algorithm, timeoutMs: CALL_TIMEOUT_MS })], {
        cwd: work,
        encoding: 'utf8',
        timeout: PROCESS_TIMEOUT_MS,
        maxBuffer: 256 * 1024 * 1024,
    });
    if (child.error || child.status !== 0) {
        throw new Error(`${testCase.name}/${algorithm}: v1 run failed: ${String(child.error?.message ?? child.stderr).slice(0, 300)}`);
    }
    const raw = JSON.parse(child.stdout);
    const hung = ['build', 'digest', 'report', 'duplicates'].filter((call) => raw[call].hang);
    if (testCase.volatile !== true && hung.join() !== (testCase.expectedHangs ?? []).join()) {
        throw new Error(`${testCase.name}/${algorithm}: v1 calls that never settled were [${hung}], expected [${testCase.expectedHangs ?? []}]; a slow machine can cause this, so rerun`);
    }
    const build = flatten(raw.build, (value) => value);
    if (testCase.volatile) {
        return { v1: 'os-dependent', build };
    }
    const reportValue = flatten(raw.report, (csv) => {
        const parsed = parseReport(csv);
        if (formatReport(parsed) !== csv) {
            throw new Error(`${testCase.name}/${algorithm}: v1's report is not byte-identical to its parsed form`);
        }
        return canonicalOrder(parsed);
    });
    const entries = Array.isArray(reportValue) ? reportValue : [];
    const duplicates = flatten(raw.duplicates, (found) =>
        Array.isArray(found) ? orderV1Duplicates(found, entries) : []);
    if (Array.isArray(duplicates) && Array.isArray(reportValue)) {
        const expected = JSON.stringify(groupDuplicates(entries));
        if (expected !== JSON.stringify(duplicates)) {
            throw new Error(`${testCase.name}/${algorithm}: v1 duplicates differ from the grouping of its own report`);
        }
    }
    const result = {
        build,
        digest: flatten(raw.digest, (value) => value ?? null),
        entries: reportValue,
        duplicates,
    };
    if (raw.unhandled.length > 0) {
        result.unhandled = raw.unhandled;
    }
    return result;
}

/**
 * Produces the full golden document for a case.
 *
 * @param {import('./cases.mjs').GoldenCase} testCase - The case.
 * @param {string} work - Scratch folder holding the trees.
 * @param {{version: string, commit: string}} v1 - Verified v1 identity.
 * @param {string} v1Path - The v1 checkout.
 * @returns {object} The golden document, ready to serialize.
 */
function runCase(testCase, work, v1, v1Path) {
    const results = {};
    for (const algorithm of testCase.algorithms ?? ALGORITHMS) {
        results[algorithm] = runOne(testCase, algorithm, work, v1Path);
    }
    const document = {
        schema: 1,
        case: testCase.name,
        description: testCase.description,
        sources: testCase.sources,
        v1,
    };
    if (testCase.batch) {
        document.batch = true;
    }
    if (testCase.requires) {
        document.requires = testCase.requires;
    }
    if (testCase.fsdigestExpect) {
        document.fsdigestExpect = testCase.fsdigestExpect;
    }
    document.results = results;
    return document;
}

/**
 * Entry point: runs the cases and writes or checks the golden files.
 *
 * @returns {number} Process exit code: 0 on success, 1 if `--check` found a difference.
 * @throws {Error} On bad arguments, a wrong v1 checkout, or a failed build.
 */
function main() {
    const options = parseArgs(process.argv.slice(2));
    const v1 = verifyV1(options.v1);
    const selected = CASES.filter((testCase) => options.only === null || testCase.name === options.only);
    if (selected.length === 0) {
        throw new Error(`no case named ${options.only}`);
    }
    const work = prepareWork();
    const differences = [];
    try {
        if (!options.check) {
            mkdirSync(options.out, { recursive: true });
        }
        let skipped = 0;
        for (const testCase of selected) {
            const reason = skipReason(testCase);
            if (reason !== null) {
                process.stderr.write(`skip ${testCase.name}: ${reason}\n`);
                skipped += 1;
                continue;
            }
            process.stderr.write(`run  ${testCase.name}\n`);
            const text = `${JSON.stringify(runCase(testCase, work, v1, options.v1), null, 2)}\n`;
            const file = join(options.out, `${testCase.name}.json`);
            if (options.check) {
                if (!existsSync(file) || readFileSync(file, 'utf8') !== text) {
                    differences.push(testCase.name);
                }
            } else {
                writeFileSync(file, text);
            }
        }
        if (skipped > 0) {
            process.stderr.write(`${skipped} case(s) skipped on this machine; their goldens were not ${options.check ? 'checked' : 'written'}\n`);
        }
        if (options.check && options.only === null) {
            const known = new Set(CASES.map((testCase) => `${testCase.name}.json`));
            for (const name of existsSync(options.out) ? readdirSync(options.out) : []) {
                if (name.endsWith('.json') && !known.has(name)) {
                    differences.push(`${name} (no such case)`);
                }
            }
        }
    } finally {
        removeTree(work);
    }
    if (differences.length > 0) {
        process.stderr.write(`golden files differ: ${differences.join(', ')}\n`);
        return 1;
    }
    return 0;
}

process.exitCode = main();
