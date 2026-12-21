#!/usr/bin/env node
// SPDX-License-Identifier: MIT OR Apache-2.0

/**
 * @file Adds the license and notice files to each per-platform npm package.
 *
 * `napi create-npm-dirs` writes one folder per platform under `npm/`, each
 * packing only its `.node` file. The platform packages carry the compiled
 * program, so they must carry the license texts and the third-party notices
 * too. Run this after `create-npm-dirs` and before publishing.
 *
 * Usage: node scripts/stage-npm.mjs [packageDir]   (default: the folder above this script)
 */

import { copyFileSync, existsSync, readdirSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

/** The files every platform package must carry, next to the package's own. */
export const LEGAL_FILES = ['LICENSE-MIT', 'LICENSE-APACHE', 'NOTICE', 'THIRD-PARTY-NOTICES'];

/**
 * Copies the legal files into every platform folder and lists them in each
 * package's `files`.
 *
 * @param {string} packageDir - The npm package folder that holds the legal files and `npm/`.
 * @returns {string[]} The platform folders that were updated, by name.
 * @throws {Error} If a legal file or the `npm/` folder is missing, or a platform
 *   folder has no `package.json`.
 */
export function stage(packageDir) {
    const npmDir = join(packageDir, 'npm');
    if (!existsSync(npmDir)) throw new Error(`no npm/ folder in ${packageDir}; run napi create-npm-dirs first`);
    for (const name of LEGAL_FILES) {
        if (!existsSync(join(packageDir, name))) throw new Error(`${name} is missing from ${packageDir}`);
    }
    const staged = [];
    const platforms = readdirSync(npmDir)
        .filter((name) => statSync(join(npmDir, name)).isDirectory())
        .sort();
    for (const platform of platforms) {
        const manifestPath = join(npmDir, platform, 'package.json');
        if (!existsSync(manifestPath)) throw new Error(`${manifestPath} is missing`);
        for (const name of LEGAL_FILES) copyFileSync(join(packageDir, name), join(npmDir, platform, name));
        const manifest = JSON.parse(readFileSync(manifestPath, 'utf8'));
        manifest.files = [...new Set([...(manifest.files ?? []), ...LEGAL_FILES])];
        writeFileSync(manifestPath, `${JSON.stringify(manifest, null, 2)}\n`);
        staged.push(platform);
    }
    return staged;
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
    const here = dirname(fileURLToPath(import.meta.url));
    const staged = stage(resolve(process.argv[2] ?? join(here, '..')));
    console.log(`staged legal files in: ${staged.join(', ')}`);
}
