# fsdigest

Content digests of files and folders for Node.js, computed in parallel by the
[fsdigest](https://github.com/pricemi115/fsdigest) Rust engine. It reproduces
the digests of
[grumptech-fs-hasher](https://www.npmjs.com/package/grumptech-fs-hasher)
v1.1.2: a folder's digest is the hash of its children's sorted digests, so
names and folder structure never change a digest.

```js
import { hash } from 'fsdigest';

const result = await hash('path/to/folder', { algorithm: 'sha256', duplicates: true });
console.log(result.rootDigest);
for (const entry of result.entries) {
  console.log(entry.status, entry.path, entry.digest);
}
```

The work runs on a thread of Node's pool, so the event loop is never blocked.
TypeScript types ship with the package. It needs Node 22 or newer.

## API

### `hash(paths, options?, signal?)`

- `paths`: a string is one file or folder, hashed as itself. An array is a
  batch, even an array of one path, hashed together as grumptech-fs-hasher
  does.
- `options.algorithm`: `md5`, `sha1`, `sha224`, `sha256` (default), `sha384`
  or `sha512`, in any case.
- `options.maxNodes`: the most files and folders to build before giving up.
  The default is 5,000,000; `0` means no limit. Links to folders are followed
  and counted every time they are reached, so a few links can stand for
  billions of entries. Keep the limit when scanning folders you do not trust.
- `options.duplicates`: also list nodes that share a digest.
- `signal`: an `AbortSignal`. One that is already aborted rejects the call
  with an `AbortError`. A call that has started cannot be stopped.

It returns a promise for an object with:

- `algorithm`, `rootDigest` (uppercase hex, absent if nothing could be hashed)
  and `elapsedMs`.
- `entries`: one per file and folder, parents before children, with `kind`
  (`file`, `dir` or `batch`), `path` (joined with `/` on every platform),
  `depth`, `size`, `digest`, `status` (`ok`, `unreadable`, `cycle` or
  `skipped`), `reason` and `legacyCsv`, the line grumptech-fs-hasher v1 writes
  for the node. A property is absent when it has no value. A batch's own
  `path` is its input paths joined with commas. Names are reported exactly as
  found, control and bidirectional-text characters included, so escape them
  before writing them to a terminal or a web page; a name that is not valid
  UTF-8 comes back with U+FFFD in place of the bad bytes.
- `duplicates` (only when requested): groups of `digest`, `paths` and
  `passthrough`.
- `totals`: `files`, `dirs`, `bytes` and `unreadable`.

Failures reject the promise. A failure inside the engine has a message that
starts with a code and a colon: `not_found`, `io`, `usage`, `too_large` or
`internal`. Read that prefix, not the error's `code` property, which is only
Node-API's coarse status. An argument of the wrong type, such as `hash(42)`,
throws immediately instead of returning a promise, and so does an option of
the wrong type, with a Node-API message that has no prefix. Paths are JavaScript
strings, so a path that is not valid UTF-8 cannot be passed in.

### `version()`

The engine version, such as `0.1.0`.

## Status

Early 0.x release: the API may change between 0.x versions. Prebuilt binaries
exist for macOS on Apple silicon, Windows on x64 and Linux on x64 (built on
Ubuntu 24.04, so it needs glibc 2.39 or newer); other platforms are not built yet,
and loading the package there fails. There is no progress reporting or
cancellation of a running call yet, and no exclude or hidden-file options.
Each call holds one of the four threads Node's pool has by default until it
finishes, so a handful of calls on huge trees can delay other file, DNS and
crypto work; a file swapped for a pipe while it is read can hold its thread
indefinitely. A digest tells you that content
matches; it is not a signature, and MD5 and SHA-1 are not safe against
deliberate collisions. See
[SECURITY.md](https://github.com/pricemi115/fsdigest/blob/main/SECURITY.md).

## License

Licensed under either of Apache License, Version 2.0 or the MIT license at
your option. The licenses of the Rust crates compiled into the binary are in
`THIRD-PARTY-NOTICES`.
