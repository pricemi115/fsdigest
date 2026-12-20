// SPDX-License-Identifier: MIT OR Apache-2.0

/**
 * @file Plans the files of the performance tree.
 *
 * The plan is a pure function of its inputs, so the same options always give
 * the same tree shape and sizes, and it can be tested without touching a disk.
 */

/**
 * Creates a small deterministic random number generator.
 *
 * @param {number} seed - Any integer.
 * @returns {() => number} A function returning numbers in [0, 1).
 */
export function lcg(seed) {
    let state = (seed >>> 0) || 1;
    return () => {
        state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
        return state / 4294967296;
    };
}

/**
 * Plans a tree of many small files and a few large ones.
 *
 * About one file in 500 is large (a thousand times the weight of a small
 * one), so most files are small while most bytes are in the large ones, like
 * a typical photo or source archive. Files are spread over three levels of
 * folders, `perFolder` to a folder.
 *
 * @param {object} options - What to plan.
 * @param {number} options.files - How many files.
 * @param {number} options.bytes - Total size in bytes; the sizes sum to exactly this.
 * @param {number} [options.perFolder=100] - Files per folder.
 * @param {number} [options.seed=1] - Seed for sizes.
 * @returns {Array<{path: string, size: number}>} One entry per file, with a
 *   `/`-separated path relative to the tree root and a size of at least 1.
 * @throws {RangeError} If `bytes` is smaller than `files`.
 */
export function planFiles({ files, bytes, perFolder = 100, seed = 1 }) {
    if (bytes < files) {
        throw new RangeError('bytes must be at least one per file');
    }
    const random = lcg(seed);
    const weights = Array.from({ length: files }, () => {
        const large = random() < 0.002;
        return (large ? 1000 : 1) * (0.5 + random());
    });
    const total = weights.reduce((sum, weight) => sum + weight, 0);
    const spare = bytes - files;
    const sizes = weights.map((weight) => 1 + Math.floor((weight / total) * spare));
    sizes[files - 1] += bytes - sizes.reduce((sum, size) => sum + size, 0);
    return sizes.map((size, index) => {
        const folder = Math.floor(index / perFolder);
        const path = `a${folder % 8}/b${Math.floor(folder / 8) % 8}/c${Math.floor(folder / 64)}/f${index}.bin`;
        return { path, size };
    });
}

/**
 * Takes the middle value of a list of numbers.
 *
 * @param {number[]} values - At least one number.
 * @returns {number} The median; the mean of the middle two for an even count.
 * @throws {RangeError} If the list is empty.
 */
export function median(values) {
    if (values.length === 0) {
        throw new RangeError('no values');
    }
    const sorted = [...values].sort((a, b) => a - b);
    const middle = Math.floor(sorted.length / 2);
    return sorted.length % 2 === 1 ? sorted[middle] : (sorted[middle - 1] + sorted[middle]) / 2;
}
