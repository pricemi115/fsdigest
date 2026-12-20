// SPDX-License-Identifier: MIT OR Apache-2.0

/**
 * @file An independent implementation of the legacy digest rules.
 *
 * Written from the legacy digest rules rather than from v1's code, it computes
 * digests and report entries straight from the files on disk. The tests compare it with
 * the goldens that v1 produced, so a disagreement means the rules as understood, the goldens
 * or this oracle is wrong. It also encodes the one place fsdigest knowingly
 * differs from v1: a folder that resolves to one of its own ancestors is cut,
 * not expanded.
 */

import { createHash } from 'node:crypto';
import { accessSync, constants, readFileSync, readdirSync, realpathSync, statSync } from 'node:fs';
import { posix } from 'node:path';

/**
 * Hashes bytes into an uppercase hex digest.
 *
 * @param {string} algorithm - A Node crypto algorithm name such as `sha256`.
 * @param {Buffer|string} data - Bytes to hash; a string is hashed as UTF-8.
 * @returns {string} Uppercase hex digest.
 */
function hashHex(algorithm, data) {
    return createHash(algorithm).update(data).digest('hex').toUpperCase();
}

/**
 * Applies the folder and batch combine rule.
 *
 * @param {string} algorithm - Algorithm name.
 * @param {Array<string|null>} childDigests - Digests of the children, null for none.
 * @returns {string|null} Null with no digests, the sole digest when there is one,
 *   otherwise the hash of the sorted digests joined without a separator.
 */
export function combine(algorithm, childDigests) {
    const present = childDigests.filter((digest) => digest !== null).sort();
    if (present.length === 0) {
        return null;
    }
    if (present.length === 1) {
        return present[0];
    }
    return hashHex(algorithm, present.join(''));
}

/**
 * Looks at a path the way v1 does: following links, and requiring read access.
 *
 * @param {string} path - Path to inspect.
 * @returns {'file'|'dir'|null} The kind, or null when the path is missing,
 *   dangling, unresolvable, unreadable, or neither a file nor a folder.
 */
function readableKind(path) {
    try {
        const info = statSync(path);
        accessSync(path, constants.R_OK);
        if (info.isFile()) {
            return 'file';
        }
        return info.isDirectory() ? 'dir' : null;
    } catch {
        return null;
    }
}

/**
 * Computes one node and everything below it.
 *
 * @param {string} algorithm - Algorithm name.
 * @param {string} path - Path of the node, as it should appear in entries.
 * @param {'file'|'dir'} kind - What the node is.
 * @param {number} depth - Nesting depth of the node.
 * @param {string[]} ancestors - Real paths of the folders above this node.
 * @param {object[]} entries - Output list; this call appends the node first, then its subtree.
 * @returns {string|null} The node's digest.
 */
function visit(algorithm, path, kind, depth, ancestors, entries) {
    const entry = { type: kind === 'file' ? 'F' : 'D', depth, path, digest: null };
    entries.push(entry);
    if (kind === 'file') {
        entry.digest = hashHex(algorithm, readFileSync(path));
        return entry.digest;
    }
    const here = realpathSync(path);
    const chain = [...ancestors, here];
    const children = [];
    for (const name of readdirSync(path)) {
        const childPath = posix.join(path, name);
        const childKind = readableKind(childPath);
        if (childKind === null) {
            continue;
        }
        if (childKind === 'dir' && chain.includes(realpathSync(childPath))) {
            continue;
        }
        children.push({ name, childPath, childKind });
    }
    children.sort((a, b) => {
        if (a.childKind !== b.childKind) {
            return a.childKind === 'dir' ? -1 : 1;
        }
        return Buffer.compare(Buffer.from(a.name), Buffer.from(b.name));
    });
    entry.digest = combine(
        algorithm,
        children.map((child) => visit(algorithm, child.childPath, child.childKind, depth + 1, chain, entries)),
    );
    return entry.digest;
}

/**
 * Computes the digest and report entries for a root source or a batch.
 *
 * @param {string} algorithm - Algorithm name.
 * @param {string[]} sources - Paths relative to the working directory; one path
 *   is a file or folder root unless `batch` is set.
 * @param {boolean} batch - Treat the sources as a batch even when there is one.
 * @param {string} cwd - Folder the paths are relative to.
 * @returns {{digest: string|null, entries: object[]}} The root digest and the
 *   entries in canonical order: within a folder, folders first and then files,
 *   each by name bytes; for a batch, folders first and then files, each group
 *   in the order supplied.
 * @throws {Error} If a root source is not a readable file or folder.
 */
export function compute(algorithm, sources, batch, cwd) {
    const previous = process.cwd();
    process.chdir(cwd);
    try {
        const entries = [];
        if (sources.length === 1 && !batch) {
            const kind = readableKind(sources[0]);
            if (kind === null) {
                throw new Error(`not a readable file or folder: ${sources[0]}`);
            }
            return { digest: visit(algorithm, sources[0], kind, 0, [], entries), entries };
        }
        const root = { type: 'B', depth: 0, path: sources.join(','), digest: null };
        entries.push(root);
        const elements = sources.map((source) => {
            const kind = readableKind(source);
            if (kind === null) {
                throw new Error(`not a readable file or folder: ${source}`);
            }
            return { source, kind };
        });
        // Folders are listed before files; within each group the supplied order holds.
        elements.sort((a, b) => (a.kind === b.kind ? 0 : a.kind === 'dir' ? -1 : 1));
        const digests = elements.map(({ source, kind }) => visit(algorithm, source, kind, 1, [], entries));
        root.digest = combine(algorithm, digests);
        return { digest: root.digest, entries };
    } finally {
        process.chdir(previous);
    }
}
