// SPDX-License-Identifier: MIT OR Apache-2.0

import assert from 'node:assert/strict';
import { test } from 'node:test';
import { chooseLicenseFile, parseTree, render } from '../lib/notices.mjs';

test('parseTree drops workspace crates, folds repeats and sorts', () => {
    const text = [
        'fsdigest v0.1.0 (/work/sources/crates/fsdigest-cli)|MIT OR Apache-2.0',
        'sha2 v0.11.3|MIT OR Apache-2.0',
        'digest v0.11.3|MIT OR Apache-2.0',
        'digest v0.11.3|MIT OR Apache-2.0 (*)',
        'fsdigest-core v0.1.0 (C:\\work\\core)|MIT OR Apache-2.0',
        '',
    ].join('\n');
    assert.deepEqual(parseTree(text), [
        { name: 'digest', version: '0.11.3', license: 'MIT OR Apache-2.0' },
        { name: 'sha2', version: '0.11.3', license: 'MIT OR Apache-2.0' },
    ]);
});

test('parseTree rejects a line it cannot read', () => {
    assert.throws(() => parseTree('what is this|MIT'), /cannot read dependency line/);
});

test('chooseLicenseFile prefers MIT for a dual license', () => {
    const files = ['Cargo.toml', 'LICENSE-APACHE', 'LICENSE-MIT', 'README.md'];
    assert.equal(chooseLicenseFile(files, 'Apache-2.0 OR MIT'), 'LICENSE-MIT');
});

test('chooseLicenseFile takes the license file of a single-license crate, or null', () => {
    assert.equal(chooseLicenseFile(['LICENSE', 'src'], 'Zlib'), 'LICENSE');
    assert.equal(chooseLicenseFile(['LICENSE', 'src'], 'MIT'), 'LICENSE');
    assert.equal(chooseLicenseFile(['LICENSE-APACHE', 'LICENSE-MIT'], 'MIT'), 'LICENSE-MIT');
    assert.equal(chooseLicenseFile(['LICENSE-APACHE'], 'Apache-2.0'), 'LICENSE-APACHE');
    assert.equal(chooseLicenseFile(['README.md'], 'Zlib'), null);
    assert.equal(chooseLicenseFile(['LICENSE-APACHE'], 'MIT OR Apache-2.0'), null);
});

test('chooseLicenseFile refuses what needs a decision', () => {
    assert.throws(() => chooseLicenseFile(['LICENSE'], '(MIT OR Apache-2.0) AND Unicode-3.0'), /manual decision/);
    assert.throws(() => chooseLicenseFile(['LICENSE-APACHE'], 'Apache-2.0 OR Zlib'), /no MIT terms/);
});

test('render lists each crate with its license text', () => {
    const text = render([
        { name: 'a', version: '1.0.0', license: 'MIT', file: 'LICENSE', text: 'Copyright A\n' },
    ]);
    assert.match(text, /^THIRD-PARTY NOTICES/);
    assert.match(text, /a 1\.0\.0\nLicense: MIT\nText: LICENSE\n/);
    assert.ok(text.endsWith('Copyright A\n'));
});
