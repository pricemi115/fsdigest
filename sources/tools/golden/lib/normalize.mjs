// SPDX-License-Identifier: MIT OR Apache-2.0

/**
 * @file Turns grumptech-fs-hasher report output into the golden format.
 *
 * v1 lists siblings in the operating system's directory order, which differs
 * between machines. The golden files use fsdigest's documented order instead
 * (folders first, then files, each by the UTF-8 bytes of the name), so
 * regenerating them anywhere gives identical bytes. Digests never depend on
 * sibling order, so reordering loses nothing.
 */

/**
 * One line of a v1 report.
 *
 * @typedef {object} Entry
 * @property {string} type - `D` folder, `F` file or `B` batch.
 * @property {number} depth - Nesting depth; the root is 0.
 * @property {string} path - Path exactly as v1 printed it (batch: elements joined by commas).
 * @property {string|null} digest - Uppercase hex digest, or null when v1 printed `undefined`.
 */

const LINE = /^\((D|F|B)\);>( *)(.*);([^;]*)$/;

/**
 * Writes entries in v1's report format, the exact inverse of `parseReport`.
 *
 * @param {Entry[]} entries - Entries to write, in the order they should appear.
 * @returns {string} One line per entry, `(T);>` + one space per depth + path +
 *   `;` + digest (the word `undefined` for none), each ending in a newline.
 */
export function formatReport(entries) {
    return entries
        .map((entry) => `(${entry.type});>${' '.repeat(entry.depth)}${entry.path};${entry.digest ?? 'undefined'}\n`)
        .join('');
}

/**
 * Parses v1's CSV report.
 *
 * @param {string} csv - Text from `FSHasher.Report()`; may be empty.
 * @returns {Entry[]} Entries in v1's own order.
 * @throws {Error} If a non-empty line does not match the report format.
 */
export function parseReport(csv) {
    const entries = [];
    for (const line of csv.split('\n')) {
        if (line === '') {
            continue;
        }
        const match = LINE.exec(line);
        if (match === null) {
            throw new Error(`unparseable report line: ${JSON.stringify(line)}`);
        }
        const [, type, indent, path, digest] = match;
        entries.push({ type, depth: indent.length, path, digest: digest === 'undefined' ? null : digest });
    }
    return entries;
}

/**
 * Returns the last path component.
 *
 * @param {string} path - A `/`-separated path.
 * @returns {string} The text after the final `/`, or the whole path.
 */
function baseName(path) {
    return path.slice(path.lastIndexOf('/') + 1);
}

/**
 * Orders sibling entries: folders before files, then by name bytes.
 *
 * @param {{entry: Entry}} a - First node.
 * @param {{entry: Entry}} b - Second node.
 * @returns {number} Negative, zero or positive, as for Array.prototype.sort.
 */
function compareSiblings(a, b) {
    if (a.entry.type !== b.entry.type) {
        return a.entry.type === 'D' ? -1 : 1;
    }
    return Buffer.compare(Buffer.from(baseName(a.entry.path)), Buffer.from(baseName(b.entry.path)));
}

/**
 * Rebuilds the report tree and lists it pre-order with siblings sorted.
 *
 * Children of a batch root are not sorted by name: v1 already lists them
 * folders first and then files, each group in the order the caller supplied,
 * and that order is part of the input.
 *
 * @param {Entry[]} entries - Entries in v1's order, pre-order with depths.
 * @returns {Entry[]} The same entries in canonical order.
 */
export function canonicalOrder(entries) {
    if (entries.length === 0) {
        return [];
    }
    const root = { entry: entries[0], children: [] };
    const stack = [root];
    for (const entry of entries.slice(1)) {
        while (stack[stack.length - 1].entry.depth >= entry.depth) {
            stack.pop();
        }
        const node = { entry, children: [] };
        stack[stack.length - 1].children.push(node);
        stack.push(node);
    }
    const out = [];
    /**
     * Appends a node and then its sorted descendants to `out`.
     *
     * @param {{entry: Entry, children: object[]}} node - Node to emit.
     * @returns {void}
     */
    const visit = (node) => {
        out.push(node.entry);
        if (node.entry.type !== 'B') {
            node.children.sort(compareSiblings);
        }
        node.children.forEach(visit);
    };
    visit(root);
    return out;
}

/**
 * Groups entries that share a digest, the way FindDuplicates does.
 *
 * @param {Entry[]} entries - Entries in canonical order.
 * @returns {Array<{digest: string|null, paths: string[]}>} Groups of two or
 *   more entries, ordered by first appearance; digest-less entries form one
 *   group under a null digest, as in v1.
 */
export function groupDuplicates(entries) {
    const groups = new Map();
    for (const entry of entries) {
        if (!groups.has(entry.digest)) {
            groups.set(entry.digest, []);
        }
        groups.get(entry.digest).push(entry.path);
    }
    return [...groups]
        .filter(([, paths]) => paths.length > 1)
        .map(([digest, paths]) => ({ digest, paths }));
}

/**
 * Puts v1's FindDuplicates result into canonical order.
 *
 * @param {Array<[string|null, string[]]>} v1Groups - Map entries from v1:
 *   digest and the paths sharing it, in v1's report order.
 * @param {Entry[]} canonical - Entries in canonical order.
 * @returns {Array<{digest: string|null, paths: string[]}>} Groups with paths
 *   sorted by canonical position and groups sorted by their first path.
 */
export function orderV1Duplicates(v1Groups, canonical) {
    const position = new Map();
    canonical.forEach((entry, index) => {
        if (!position.has(entry.path)) {
            position.set(entry.path, index);
        }
    });
    /**
     * Gives a path its position in the canonical report.
     *
     * @param {string} path - An entry path.
     * @returns {number} Index of its first entry, or a large number if absent.
     */
    const rank = (path) => position.get(path) ?? Number.MAX_SAFE_INTEGER;
    return v1Groups
        .map(([digest, paths]) => ({
            digest: digest ?? null,
            paths: [...paths].sort((a, b) => rank(a) - rank(b)),
        }))
        .sort((a, b) => rank(a.paths[0]) - rank(b.paths[0]));
}
