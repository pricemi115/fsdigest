#!/usr/bin/env node
// SPDX-License-Identifier: MIT OR Apache-2.0

/**
 * @file Writes or checks THIRD-PARTY-NOTICES at the repository root.
 *
 * Usage:
 *   node notices.mjs           write the file
 *   node notices.mjs --check   change nothing; exit 1 if the file is out of date
 *
 * The crates come from `cargo tree` over every target platform, so crates used
 * only on Windows are covered too. Procedural-macro crates run at build time
 * and are not linked into anything, so they are left out. Each crate's license file is read from the
 * local Cargo cache, so build once first. Only crates that end up in the
 * shipped programs are listed; test-only crates are left out.
 */

import { spawnSync } from 'node:child_process';
import { existsSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { chooseLicenseFile, parseTree, render } from './lib/notices.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const sources = resolve(here, '..', '..');
const output = resolve(sources, '..', 'THIRD-PARTY-NOTICES');

/**
 * License texts for crates that declare a license but ship no file for it.
 * Each value is a file in `licenses/`; see its README for where it came from.
 */
const FALLBACKS = {
    napi: 'napi-rs.txt',
    'napi-sys': 'napi-rs.txt',
};

/**
 * Runs a Cargo command in the workspace and returns its output.
 *
 * @param {string[]} args - Arguments after `cargo`.
 * @returns {string} Standard output.
 * @throws {Error} If the command fails.
 */
function cargo(args) {
    const result = spawnSync('cargo', args, { cwd: sources, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 });
    if (result.status !== 0) throw new Error(`cargo ${args.join(' ')} failed:\n${result.stderr}`);
    return result.stdout;
}

/**
 * Builds the notices text for the current dependency set.
 *
 * @returns {string} The file's content.
 * @throws {Error} If a crate's folder or license file cannot be found.
 */
function build() {
    const crates = parseTree(
        cargo(['tree', '--workspace', '-e', 'normal,no-proc-macro', '--target', 'all', '--prefix', 'none', '--format', '{p}|{l}']),
    );
    const metadata = JSON.parse(cargo(['metadata', '--format-version', '1', '--locked']));
    const folders = new Map(
        metadata.packages.map((p) => [`${p.name} ${p.version}`, dirname(p.manifest_path)]),
    );
    const entries = crates.map((crate) => {
        const folder = folders.get(`${crate.name} ${crate.version}`);
        if (!folder || !existsSync(folder)) {
            throw new Error(`no source folder for ${crate.name} ${crate.version}; run cargo build first`);
        }
        const file = chooseLicenseFile(readdirSync(folder), crate.license);
        if (file) return { ...crate, file, text: readFileSync(join(folder, file), 'utf8') };
        const fallback = FALLBACKS[crate.name];
        if (!fallback || crate.license !== 'MIT') throw new Error(`no license file in ${folder}`);
        return {
            ...crate,
            file: `tools/notices/licenses/${fallback}`,
            text: readFileSync(join(here, 'licenses', fallback), 'utf8'),
        };
    });
    return render(entries);
}

const check = process.argv.includes('--check');
const wanted = build();
if (check) {
    const current = existsSync(output) ? readFileSync(output, 'utf8') : '';
    if (current !== wanted) {
        console.error('THIRD-PARTY-NOTICES is out of date; run: node sources/tools/notices/notices.mjs');
        process.exit(1);
    }
    console.log('THIRD-PARTY-NOTICES is up to date');
} else {
    writeFileSync(output, wanted);
    console.log(`wrote ${output}`);
}
