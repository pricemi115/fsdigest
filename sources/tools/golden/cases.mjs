// SPDX-License-Identifier: MIT OR Apache-2.0

/**
 * @file The list of golden cases: which paths to hash and why.
 *
 * Each case names paths relative to the scratch folder in which the committed
 * trees (`fixtures/trees`) and the manifest trees (`fixtures/test-trees.manifest`)
 * have been placed side by side.
 */

/**
 * One golden case.
 *
 * @typedef {object} GoldenCase
 * @property {string} name - File name stem of the golden file.
 * @property {string} description - What the case exercises.
 * @property {string[]} sources - Paths to hash; more than one makes a batch.
 * @property {boolean} [batch] - Treat a single source as a one-element batch.
 * @property {string[]} [algorithms] - Algorithms to run; defaults to all six.
 * @property {boolean} [volatile] - v1's result depends on the operating
 *   system, so only the fact that v1 terminates is recorded.
 * @property {'symlinks'|'unreadable'} [requires] - Capability the case needs.
 * @property {Array<'build'|'digest'|'report'|'duplicates'>} [expectedHangs] - v1 calls
 *   that never settle for this case; any other hang is treated as a failed run.
 * @property {object} [fsdigestExpect] - What fsdigest must do where it
 *   deliberately differs from, or adds to, v1.
 */

export const ALGORITHMS = ['md5', 'sha1', 'sha224', 'sha256', 'sha384', 'sha512'];

const BACON = 'sample/folder-a/folder-b/bacon_ipsum.txt';

/** @type {GoldenCase[]} */
export const CASES = [
    {
        name: 'sample',
        description: 'The original v1 test tree: nested folders, a folder that duplicates another under a different file name, and several single-child folders.',
        sources: ['sample'],
    },
    {
        name: 'sample-file',
        description: 'A single file as the root. v1 reports one line, and its duplicate scan never finishes on a file root.',
        sources: [BACON],
        expectedHangs: ['duplicates'],
    },
    {
        name: 'sample-folder-b',
        description: 'A folder of two files: the basic combine rule.',
        sources: ['sample/folder-a/folder-b'],
    },
    {
        name: 'sample-folder-c',
        description: 'A folder with one file: the digest passes through unchanged.',
        sources: ['sample/folder-c'],
    },
    {
        name: 'path-dot-prefix',
        description: 'A root written with a leading ./: the root path prints as given, while child paths come from path.join and lose the prefix.',
        sources: ['./sample/folder-c'],
    },
    {
        name: 'path-trailing-slash',
        description: 'A root written with a trailing slash: the root path prints as given, and child paths do not gain a second slash.',
        sources: ['sample/folder-c/'],
    },
    {
        name: 'sample-batch',
        description: 'A batch of two files and a folder, the same call v1 makes in its own test script.',
        sources: [BACON, 'sample/folder-a/folder-b-copy/bacon_ipsum.txt', 'sample/folder-c'],
    },
    {
        name: 'batch-repeated',
        description: 'A batch naming the same file twice: repeats count.',
        sources: [BACON, BACON],
    },
    {
        name: 'batch-single-element',
        description: 'A batch with one element, which passes through like a single-child folder.',
        sources: [BACON],
        batch: true,
    },
    {
        name: 'chain-single',
        description: 'Folders nested three deep around one file: equals the file.',
        sources: ['chain-single'],
    },
    {
        name: 'chain-fork',
        description: 'a/{b/{x}, y}: a single-child folder collapses, then combines with its sibling.',
        sources: ['chain-fork'],
    },
    {
        name: 'dup-content',
        description: 'Identical content under different names and folders, plus two zero-byte files.',
        sources: ['dup-content'],
    },
    {
        name: 'empty-file',
        description: 'A zero-byte file as the root.',
        sources: ['dup-content/empty-1.bin'],
        expectedHangs: ['duplicates'],
    },
    {
        name: 'unicode',
        description: 'File and folder names with spaces, accented letters, Japanese and an emoji.',
        sources: ['unicode'],
    },
    {
        name: 'hidden',
        description: 'A dot file and a dot folder beside a visible file: v1 includes all of them.',
        sources: ['hidden'],
    },
    {
        name: 'hidden-dsstore',
        description: 'A file named .DS_Store beside a visible file: v1 includes it.',
        sources: ['hidden-dsstore'],
    },
    {
        name: 'empty-dir',
        description: 'A folder with nothing in it: no digest.',
        sources: ['empty-dir'],
    },
    {
        name: 'interleaved-empty',
        description: 'Empty folders alternating with files, at two levels: they must contribute nothing and must not disturb the order of the other digests.',
        sources: ['interleaved-empty'],
    },
    {
        name: 'nested-empty-only',
        description: 'Only empty folders, nested: no digest.',
        sources: ['nested-empty-only'],
    },
    {
        name: 'nested-empty-with-file',
        description: 'One file plus nested empty folders: equals the file.',
        sources: ['nested-empty-with-file'],
    },
    {
        name: 'large-file',
        description: 'A file of 1,060,921 bytes, not a multiple of any common read buffer, beside a small file.',
        sources: ['large-file'],
    },
    {
        name: 'unreadable',
        description: 'A file the user cannot read: v1 drops it silently. fsdigest drops it from the digest and reports it.',
        sources: ['unreadable'],
        requires: 'unreadable',
        fsdigestExpect: { statuses: { 'unreadable/secret.txt': 'unreadable' } },
    },
    {
        name: 'link-file',
        description: 'A symlink to a file in the same folder: followed, so the content counts twice.',
        sources: ['link-file'],
        requires: 'symlinks',
    },
    {
        name: 'link-dir',
        description: 'A symlink to a sibling folder: followed, so the folder counts twice.',
        sources: ['link-dir'],
        requires: 'symlinks',
    },
    {
        name: 'link-twice',
        description: 'Two sibling links to the same folder, which is not a loop: all three count.',
        sources: ['link-twice'],
        requires: 'symlinks',
    },
    {
        name: 'link-dangling',
        description: 'A link to a missing file: v1 skips it silently. fsdigest skips it in the digest and reports it.',
        sources: ['link-dangling'],
        requires: 'symlinks',
        fsdigestExpect: { statuses: { 'link-dangling/old': 'unreadable (broken link)' } },
    },
    {
        name: 'link-root',
        description: 'The root path is itself a link to a folder: followed, and reported under the link path.',
        sources: ['link-root-link'],
        requires: 'symlinks',
    },
    {
        name: 'link-chain',
        description: 'Two links pointing at each other: v1 skips both because the operating system refuses to resolve them. fsdigest does the same and reports a link-chain cycle.',
        sources: ['link-chain'],
        requires: 'symlinks',
        fsdigestExpect: { statuses: { 'link-chain/x': 'cycle (link chain)', 'link-chain/y': 'cycle (link chain)' } },
    },
    {
        name: 'link-cycle',
        description: 'A link back to an ancestor folder. v1 does not loop forever: it stops when the operating system runs out of symlink hops, so its digest is an artifact of that limit. fsdigest cuts the cycle and must equal the same tree without the link.',
        sources: ['link-cycle'],
        requires: 'symlinks',
        volatile: true,
        fsdigestExpect: {
            digestEqualsCase: 'link-cycle-baseline',
            statuses: { 'link-cycle/a/b/up': 'cycle (ancestor)' },
        },
    },
    {
        name: 'link-cycle-baseline',
        description: 'The link-cycle tree with the link replaced by an empty folder; the expected digest for link-cycle.',
        sources: ['link-cycle-baseline'],
    },
    {
        name: 'error-missing-path',
        description: 'A path that does not exist: v1 never settles. fsdigest returns an error.',
        sources: ['does-not-exist'],
        algorithms: ['sha256'],
        expectedHangs: ['build'],
        fsdigestExpect: { error: 'path not found' },
    },
    {
        name: 'error-bad-algorithm',
        description: 'An algorithm name v1 does not list: v1 yields null digests and an unhandled rejection. fsdigest returns an error before any work.',
        sources: ['dup-content'],
        algorithms: ['bogus'],
        fsdigestExpect: { error: 'unknown algorithm' },
    },
];
