// SPDX-License-Identifier: MIT OR Apache-2.0

/**
 * @file Tests scripts/stage-npm.mjs on a throwaway package folder.
 */

import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync, existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, beforeEach, test } from 'node:test';
import { LEGAL_FILES, stage } from '../scripts/stage-npm.mjs';

let dir;

beforeEach(() => {
    dir = mkdtempSync(join(tmpdir(), 'fsdigest-stage-'));
    for (const name of LEGAL_FILES) writeFileSync(join(dir, name), `text of ${name}\n`);
    for (const platform of ['darwin-arm64', 'linux-x64-gnu']) {
        mkdirSync(join(dir, 'npm', platform), { recursive: true });
        writeFileSync(
            join(dir, 'npm', platform, 'package.json'),
            JSON.stringify({ name: `x-${platform}`, files: [`x.${platform}.node`] }),
        );
    }
});

afterEach(() => {
    rmSync(dir, { recursive: true, force: true });
});

test('copies the legal files and lists them in files, keeping the binary', () => {
    assert.deepEqual(stage(dir), ['darwin-arm64', 'linux-x64-gnu']);
    for (const platform of ['darwin-arm64', 'linux-x64-gnu']) {
        const manifest = JSON.parse(readFileSync(join(dir, 'npm', platform, 'package.json'), 'utf8'));
        assert.deepEqual(manifest.files, [`x.${platform}.node`, ...LEGAL_FILES]);
        for (const name of LEGAL_FILES) {
            assert.equal(readFileSync(join(dir, 'npm', platform, name), 'utf8'), `text of ${name}\n`);
        }
    }
});

test('ignores stray files next to the platform folders', () => {
    writeFileSync(join(dir, 'npm', '.DS_Store'), 'x');
    assert.deepEqual(stage(dir), ['darwin-arm64', 'linux-x64-gnu']);
});

test('running twice does not repeat entries', () => {
    stage(dir);
    stage(dir);
    const manifest = JSON.parse(readFileSync(join(dir, 'npm', 'darwin-arm64', 'package.json'), 'utf8'));
    assert.equal(manifest.files.length, 1 + LEGAL_FILES.length);
});

test('refuses to run without npm folders or without a legal file', () => {
    rmSync(join(dir, 'npm'), { recursive: true });
    assert.throws(() => stage(dir), /no npm\/ folder/);
    mkdirSync(join(dir, 'npm', 'a'), { recursive: true });
    rmSync(join(dir, 'NOTICE'));
    assert.throws(() => stage(dir), /NOTICE is missing/);
    assert.ok(!existsSync(join(dir, 'npm', 'a', 'LICENSE-MIT')));
});
