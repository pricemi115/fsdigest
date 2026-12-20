// SPDX-License-Identifier: MIT OR Apache-2.0

/**
 * @file Shared helpers for assembling the scratch folder the golden cases run in.
 */

import { cpSync, mkdtempSync, readFileSync, symlinkSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { buildTrees, parseManifest, removeTree } from './manifest.mjs';

/** Absolute path of `sources/fixtures`. */
export const fixturesDir = resolve(dirname(fileURLToPath(import.meta.url)), '..', '..', '..', 'fixtures');

/**
 * Tests whether this process may create symlinks (Windows often forbids it).
 *
 * @returns {boolean} True when a symlink could be created and removed.
 */
export function canSymlink() {
    const probe = mkdtempSync(join(tmpdir(), 'fsdigest-probe-'));
    try {
        symlinkSync('target', join(probe, 'link'));
        return true;
    } catch {
        return false;
    } finally {
        removeTree(probe);
    }
}

/**
 * Builds a scratch folder holding every tree the cases refer to.
 *
 * Committed trees are copied without any `.DS_Store`, which Finder can add to
 * a browsed folder and which a digest would include. Symlink operations are
 * left out when symlinks cannot be created; the cases that need them are
 * skipped by `skipReason`.
 *
 * @returns {string} Path of the new scratch folder; remove it with `removeTree`.
 * @throws {Error} If copying or building fails (the partial folder is removed first).
 */
export function prepareWork() {
    const work = mkdtempSync(join(tmpdir(), 'fsdigest-golden-'));
    try {
        cpSync(join(fixturesDir, 'trees'), work, {
            recursive: true,
            filter: (source) => basename(source) !== '.DS_Store',
        });
        const symlinks = canSymlink();
        const ops = parseManifest(readFileSync(join(fixturesDir, 'test-trees.manifest'), 'utf8'))
            .filter((op) => symlinks || op.op !== 'symlink');
        buildTrees(ops, work);
    } catch (error) {
        removeTree(work);
        throw error;
    }
    return work;
}

/**
 * Decides whether a case can run on this machine.
 *
 * @param {{requires?: string}} testCase - The case.
 * @returns {string|null} A reason to skip, or null when it can run.
 */
export function skipReason(testCase) {
    if (testCase.requires === 'symlinks' && !canSymlink()) {
        return 'this process cannot create symlinks';
    }
    if (testCase.requires === 'unreadable' && (process.platform === 'win32' || process.getuid?.() === 0)) {
        return 'a file cannot be made unreadable for this user';
    }
    return null;
}
