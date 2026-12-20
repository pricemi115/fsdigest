#!/usr/bin/env node
// SPDX-License-Identifier: MIT OR Apache-2.0

/**
 * @file Generates a large tree and times grumptech-fs-hasher v1 against fsdigest.
 *
 * Usage:
 *   node perf.mjs generate <dir> [--files 50000] [--bytes 2000000000]
 *   node perf.mjs compare  <dir> --v1 <checkout> [--bin <fsdigest>] [--runs 3] [--alg sha256]
 *
 * `generate` writes the tree. `compare` runs each tool once to warm the file
 * cache, then `--runs` timed runs each, alternating, and prints the medians.
 * Both must report the same root digest or the run fails. v1's time covers
 * `Build` plus `Compute`; fsdigest's covers the whole process, start-up
 * included. The tree and the cache are warm, so this measures hashing and
 * scheduling, not the disk. Run fsdigest from a release build.
 */

import { spawnSync } from 'node:child_process';
import { cpus, platform, release } from 'node:os';
import { existsSync, mkdirSync, writeFileSync } from 'node:fs';
import { randomBytes } from 'node:crypto';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { parseArgs } from 'node:util';
import { median, planFiles } from './lib/plan.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const BLOCK_SIZE = 4 * 1024 * 1024;

/**
 * Writes the planned tree under `dir`.
 *
 * Each file's bytes come from a shared random block read at a different
 * offset, so contents differ without generating gigabytes of randomness.
 *
 * @param {string} dir - The folder to create; it must not exist yet.
 * @param {number} files - How many files.
 * @param {number} bytes - Total size in bytes.
 * @returns {void}
 * @throws {Error} If `dir` already exists.
 */
function generate(dir, files, bytes) {
    if (existsSync(dir)) {
        throw new Error(`${dir} already exists; choose a new folder`);
    }
    const block = randomBytes(BLOCK_SIZE);
    const doubled = Buffer.concat([block, block]);
    planFiles({ files, bytes }).forEach(({ path, size }, index) => {
        const target = join(dir, path);
        mkdirSync(dirname(target), { recursive: true });
        const parts = [];
        let left = size;
        let offset = (index * 7919) % BLOCK_SIZE;
        while (left > 0) {
            const take = Math.min(left, BLOCK_SIZE);
            parts.push(doubled.subarray(offset, offset + take));
            left -= take;
            offset = (offset + take) % BLOCK_SIZE;
        }
        writeFileSync(target, parts.length === 1 ? parts[0] : Buffer.concat(parts));
    });
}

/**
 * Times one v1 run.
 *
 * @param {{FSHasher: new () => any}} module - The loaded v1 module.
 * @param {string} dir - The tree to hash.
 * @param {string} algorithm - The algorithm name.
 * @returns {Promise<{ms: number, digest: string}>} Milliseconds for `Build` plus `Compute`, and the root digest.
 */
async function timeV1(module, dir, algorithm) {
    const hasher = new module.FSHasher();
    const start = performance.now();
    await hasher.Build(dir);
    const digest = await hasher.Compute(algorithm);
    return { ms: performance.now() - start, digest };
}

/**
 * Times one fsdigest run as a child process.
 *
 * @param {string} bin - Path to the fsdigest executable.
 * @param {string} dir - The tree to hash.
 * @param {string} algorithm - The algorithm name.
 * @returns {{ms: number, digest: string}} Milliseconds for the process, and the root digest.
 * @throws {Error} If the process fails.
 */
function timeFsdigest(bin, dir, algorithm) {
    const start = performance.now();
    const result = spawnSync(bin, ['--alg', algorithm, '--format', 'jsonl', dir], {
        encoding: 'utf8',
        maxBuffer: 1 << 30,
    });
    const ms = performance.now() - start;
    if (result.status !== 0 && result.status !== 1) {
        throw new Error(`fsdigest failed (${result.status}): ${result.stderr}`);
    }
    const summary = result.stdout.trimEnd().split('\n').at(-1);
    return { ms, digest: JSON.parse(summary).root_digest };
}

/**
 * Runs the comparison and prints a Markdown summary.
 *
 * @param {string} dir - The tree to hash.
 * @param {{v1: string, bin: string, runs: number, alg: string}} options - Tool locations and counts.
 * @returns {Promise<void>}
 * @throws {Error} If the two tools disagree on the root digest.
 */
async function compare(dir, { v1, bin, runs, alg }) {
    const module = await import(pathToFileURL(join(v1, 'dist', 'grumptech-fs-hasher.js')).href);
    const version = spawnSync(bin, ['--version'], { encoding: 'utf8' }).stdout.trim();
    const expected = (await timeV1(module, dir, alg)).digest;
    if (timeFsdigest(bin, dir, alg).digest !== expected) {
        throw new Error('the tools disagree on the root digest');
    }
    const oldTimes = [];
    const newTimes = [];
    for (let i = 0; i < runs; i++) {
        oldTimes.push((await timeV1(module, dir, alg)).ms);
        const run = timeFsdigest(bin, dir, alg);
        if (run.digest !== expected) {
            throw new Error('the tools disagree on the root digest');
        }
        newTimes.push(run.ms);
    }
    const oldMedian = median(oldTimes);
    const newMedian = median(newTimes);
    const seconds = (ms) => (ms / 1000).toFixed(2);
    console.log(`Machine: ${cpus().length} x ${cpus()[0].model}, ${platform()} ${release()}, Node ${process.version}`);
    console.log(`Tools:   ${version}; grumptech-fs-hasher v1 at ${resolve(v1)}`);
    console.log(`Tree:    ${dir}, algorithm ${alg}, root digest ${expected}`);
    console.log(`Runs:    1 warm-up then ${runs} timed each, alternating, file cache warm\n`);
    console.log('| tool | runs (s) | median (s) |');
    console.log('|---|---|---|');
    console.log(`| v1 (Build + Compute) | ${oldTimes.map(seconds).join(', ')} | ${seconds(oldMedian)} |`);
    console.log(`| fsdigest (whole process) | ${newTimes.map(seconds).join(', ')} | ${seconds(newMedian)} |`);
    console.log(`\nfsdigest is ${(oldMedian / newMedian).toFixed(1)}x as fast as v1.`);
}

/**
 * Entry point.
 *
 * @returns {Promise<void>}
 */
async function main() {
    const { values, positionals } = parseArgs({
        allowPositionals: true,
        options: {
            files: { type: 'string', default: '50000' },
            bytes: { type: 'string', default: '2000000000' },
            v1: { type: 'string' },
            bin: { type: 'string', default: resolve(here, '../../target/release/fsdigest') },
            runs: { type: 'string', default: '3' },
            alg: { type: 'string', default: 'sha256' },
        },
    });
    const [command, dir] = positionals;
    if (command === 'generate' && dir) {
        generate(resolve(dir), Number(values.files), Number(values.bytes));
    } else if (command === 'compare' && dir && values.v1) {
        await compare(resolve(dir), { v1: values.v1, bin: values.bin, runs: Number(values.runs), alg: values.alg });
    } else {
        console.error('usage: perf.mjs generate <dir> [--files N] [--bytes N]\n       perf.mjs compare <dir> --v1 <checkout> [--bin <fsdigest>] [--runs N] [--alg name]');
        process.exitCode = 2;
    }
}

await main();
