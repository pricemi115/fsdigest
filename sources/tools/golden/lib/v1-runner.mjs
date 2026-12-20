// SPDX-License-Identifier: MIT OR Apache-2.0

/**
 * @file Child-process worker that drives grumptech-fs-hasher v1 once.
 *
 * Run as `node v1-runner.mjs '<json>'` with the working directory set to the
 * folder holding the fixture trees. The JSON argument has `v1Path` (the v1
 * checkout), `sources` (a path string, or an array for a batch), `algorithm`
 * and `timeoutMs`. It prints one JSON object on stdout. Each v1 call is
 * wrapped separately, because v1 can leave a promise unresolved forever
 * (missing path, single-file duplicate scan) and one hung call must not hide
 * the others.
 */

import { join } from 'node:path';
import { pathToFileURL } from 'node:url';

const { v1Path, sources, algorithm, timeoutMs } = JSON.parse(process.argv[2]);
const unhandled = [];
const SETTLE_MS = 300;

process.on('unhandledRejection', (reason) => {
    unhandled.push(String(reason?.message ?? reason));
});

/**
 * Awaits a promise-returning v1 call with a time limit.
 *
 * @param {() => Promise<unknown>} fn - The v1 call to make.
 * @returns {Promise<{ok: unknown}|{hang: true}|{error: string}>} The value, a
 *   hang marker when the call is still pending after `timeoutMs`, or the
 *   thrown error's message.
 */
async function guarded(fn) {
    let timer;
    const limit = new Promise((resolve) => {
        timer = setTimeout(() => resolve({ hang: true }), timeoutMs);
    });
    try {
        return await Promise.race([fn().then((ok) => ({ ok })), limit]);
    } catch (error) {
        return { error: String(error?.message ?? error) };
    } finally {
        clearTimeout(timer);
    }
}

const v1Module = await import(pathToFileURL(join(v1Path, 'dist', 'grumptech-fs-hasher.js')).href);
const hasher = new v1Module.FSHasher();

const build = await guarded(() => hasher.Build(sources));
const digest = await guarded(() => hasher.Compute(algorithm));
const report = await guarded(() => hasher.Report());
const duplicates = await guarded(async () => {
    const found = await hasher.FindDuplicates();
    return found instanceof Map ? [...found] : found;
});

// v1 can raise unhandled rejections after its calls have settled (a folder's
// rejection arrives after its children's), so wait before collecting them.
await new Promise((resolve) => setTimeout(resolve, SETTLE_MS));

// Exit only after stdout has drained: a pipe write is asynchronous, and exiting
// early truncates large reports. Exiting at all is needed because v1 can leave
// handles open.
process.stdout.write(JSON.stringify({ build, digest, report, duplicates, unhandled }), () => process.exit(0));
