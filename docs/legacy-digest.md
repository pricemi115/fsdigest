# Legacy digest specification

This is the compatibility contract for fsdigest's `legacy` digest mode, which must reproduce grumptech-fs-hasher v1.1.2 (the npm package, git tag `v1.1.2`). It comes from reading that release's `src/*.mjs`. Each rule was confirmed by running its built `dist/grumptech-fs-hasher.js` (Node 22.11) over the fixture trees. The results are committed as `sources/fixtures/golden/*.json` (see `sources/fixtures/README.md`), and an independent oracle (`sources/tools/golden/lib/spec-oracle.mjs`) written from these rules reproduces every stable golden (checked 2026-12-20). Rules marked *(code reading)* were not exercised.

Where fsdigest deliberately differs from v1, the text says so. Those differences are collected in section 7.

## 1. Node kinds

| Kind | Created when | Report tag |
|---|---|---|
| File | `fs.stat` says `isFile()` and `fs.access(R_OK)` succeeds | `(F)` |
| Directory | `fs.stat` says `isDirectory()` and `R_OK` succeeds | `(D)` |
| Batch | The root source is an array, and every non-empty element is a readable file or directory | `(B)` |

- `fs.stat` follows symlinks, so a link to a file is a File and a link to a directory is a Directory. Verified (`link-file`, `link-dir`).
- Any child that fails the `R_OK` check is skipped silently. Verified for an unreadable file (`unreadable`), a dangling link (`link-dangling`) and a link chain the OS refuses to resolve (`link-chain`).
- Anything else (FIFO, socket, device) is skipped silently. *(code reading)* fsdigest records such a node with status `skipped`; it is left out of digests and the legacy report, is not counted as unreadable, and does not change the exit status. As a root path it is an error.
- A Batch exists only at the root, at depth 0. Its `Source` is the element paths joined with `,`.
- Dot files and hidden items (`.DS_Store`, `.git/`, Windows Hidden/System attributes) are always included, as in v1. Verified for dot files and a `.DS_Store` (`hidden`, `hidden-dsstore`); the Windows attributes are *(code reading)*.

## 1a. Symlinks and loops (fsdigest rules)

Symlinks, including Windows directory symlinks and junctions, are followed as v1 does. v1 has no loop handling, so these rules only add safety. None of them changes a digest v1 could actually produce.

| Situation | Example | fsdigest behavior |
|---|---|---|
| Link to a file or folder elsewhere | `docs → /Volumes/x/docs` | Followed. The target's content is hashed in place, as in v1. |
| **Ancestor cycle**: a folder resolves to a folder already on the current descent path | `a/b/up → ../..` | Not descended. The node gets status `Cycle(Ancestor)` and is excluded from its parent's digest. Detected by comparing canonical paths against the stack of canonical ancestor paths, which works the same on macOS, Linux and Windows. |
| **Link chain that never resolves** (ELOOP) | `x → y`, `y → x` | Status `Cycle(LinkChain)`, excluded. |
| **Same target reached twice, not a cycle** | `l1 → shared/`, `l2 → shared/` as siblings | Hashed at each place, so it counts twice in the parent, exactly as in v1. This is not a loop. Bounded, because each path is finite once ancestor cycles are cut. |
| **Dangling link** | `old → missing.txt` | v1 skips it silently (`access()` fails). fsdigest excludes it from the digest for parity, but reports status `Unreadable("broken link")`. |
| Root path is itself a link | `fsdigest ~/link-to-folder` | Followed. Paths in the report keep the link path the caller gave, not the resolved target. |

Every `Cycle` or broken-link node is reported in fsdigest's status channel (the JSON-lines output and the exit code), raises CLI exit code 1, and surfaces as a PowerShell `Write-Error`. Nothing is dropped silently. The legacy CSV report stays byte-compatible with v1, so it omits these nodes exactly as v1 does (verified: the `link-dangling` and `link-chain` goldens list no entry for them).

## 2. File digest

```
file_digest = UPPER( hex( H( raw file bytes ) ) )
```

- `H` is the selected algorithm. The empty file gives `H("")`. For SHA-256 that is `E3B0C442…7852B855` (verified).
- The digest is undefined when the file can't be opened or read (EACCES and other errors) or when the algorithm is unknown. Nothing is surfaced to the caller.

## 3. Directory and Batch digest (the core rule)

```
ds      = [ d for d in child_digests if d is not undefined/null ]
ds      = sort(ds)                          # ascending, by the ASCII of the uppercase hex string
if len(ds) == 0:  digest = undefined
if len(ds) == 1:  digest = ds[0]            # passthrough, NOT re-hashed
if len(ds) >= 2:  digest = UPPER( hex( H( ds[0] ‖ ds[1] ‖ … ‖ ds[n-1] ) ) )
                                            # ‖ = concatenation of the hex *strings* as UTF-8/ASCII bytes
```

Verified examples, SHA-256 over `test/sample_data`:

| Item | Digest |
|---|---|
| `folder-b/bacon_ipsum.txt` | `136F536EF23C6E50B180731D66A77B4A09947D20BCFA0C536F10951F8FAD1F28` |
| `folder-b/zombie_ipsum.txt` | `83D5B610FA33E2860533838D09A40FDA87606DCB77F22EE41198BC0DBB9590F9` |
| `folder-c/pirate_ipsum.txt` | `860371EC28DF4F11D0BB44358B9555EC3D878955E43621178464D3757E862D82` |
| `folder-a/cupcake_ipsum.txt` | `9CBDEE18CF9227D24F3323D19004E149D954B8AE81950FFF9C897D150CE7A01F` |
| `folder-a/folder-b` (2 files) | `45967652B9AA242A1EC07B816B6A8C8BD3ECEA35A9EA1FC7ADCCD569F23B3AFF` (equals H(zombie‖bacon) after sorting) |
| `folder-c` (1 file) | `860371EC…7E862D82` (same as `pirate_ipsum.txt`) |
| `folder-a` | `D6181F53A9358FC362788CEE709918C6E8CB185A3C2AD6E7AF463E2C4A544AEF` |
| `sample_data` (root) | `DDFD566C785BC239259C1371D4FD88F4CABFE601E1D89B23156410BD13051F8F` |
| Batch `[bacon, bacon-copy, folder-c]` | `37C9A4D7FDBBFB3667913CCDE2ECA31D996DA35CC7300D7EB1209E18287206E1` (repeats count) |

Each value matches a committed golden (`sample`, `sample-batch`, `sample-folder-b`, `sample-folder-c`). The goldens are authoritative.

### Consequences legacy mode reproduces

- **Name-agnostic.** Renaming files or folders never changes any digest.
- **Structure-collapsing.** A single-child folder equals its child, so `dir{dir{A}} == A` and `dir{dir{A},B} == dir{A,B}`.
- **Empty folders vanish.** An empty folder has no digest and contributes nothing to its parent. `{bacon, zombie, empty/}` equals `{bacon, zombie}` (verified).
- **Files and folders are indistinguishable** in the combination. No type tag is hashed.
- **Duplicate content counts.** Two identical children contribute their digest twice.

### Comparator edge case

v1 sorts the child *results*, including undefined ones, with a comparator that treats undefined as equal to everything. That comparator is not transitive, so in principle undefined entries can stop the defined digests from ending up fully sorted. The two probe trees (an empty subfolder among 2 and among 3 files) both matched the "drop then sort" rule. fsdigest defines legacy mode as **drop nulls, then sort**. The golden suite includes trees with several empty subfolders interleaved among files. If v1 ever disagrees on one of those, treat it as a v1 bug and record it in the golden file as a known divergence. Verified 2026-12-20: the `interleaved-empty` golden, with empty folders alternating with files at two levels, agrees with "drop nulls, then sort" for all six algorithms, so there is no known divergence.

## 4. Algorithms

- Listed in `HASH_ALGORITHMS`: `md5`, `sha224`, `sha256` (default), `sha384`, `sha512`.
- Any other name is passed through to OpenSSL. `sha1` works (verified), and others depend on the Node build.
- An unknown name makes every digest undefined or null and causes an unhandled rejection (verified).

fsdigest supports exactly `md5`, `sha1`, `sha224`, `sha256`, `sha384` and `sha512`, and returns an explicit error for anything else.

## 5. Report (CSV)

```
<tag>;><indent><path>;<digest>\n
```

- `<indent>` is `depth` spaces, with the root at depth 0. The separator really is `;>` (verified).
- `<digest>` is printed as `undefined` when absent.
- Order is pre-order. Within each folder, subfolders come first, then files, each in `readdir` order (OS-dependent). For a file root, the report is a single line.
- A Batch root lists its elements folders first, then files, each group in the order the caller supplied them (verified: `sample-batch`). fsdigest keeps that rule and never name-sorts batch elements.
- The root path is printed exactly as supplied (`./x` and `x/` stay as written; verified: `path-dot-prefix`, `path-trailing-slash`). Child paths are built with `path.join(parent, name)`, which normalizes: the `./` prefix is lost, a trailing `/` is not doubled, and `..` collapses. v1 on Windows joins with `\`; fsdigest legacy mode uses `/` on every platform, and path text is not part of any digest.
- Bytes: `(D|F|B);>` + one space per depth + path + `;` + digest (`undefined` for none) + `\n` after every line, including the last. The generator fails if a v1 report does not equal its parsed form re-serialized, so the goldens pin this format.

fsdigest's legacy CSV keeps the line format byte-for-byte. Sibling order becomes **directories first, then files, each sorted by Unicode code point of the file name**. That is the same as UTF-8 byte order, so Rust compares the bytes directly. The order is deterministic, and it is a documented behavior change. Every layer (npm, Swift, PowerShell) receives this order from the core and must not re-sort.

## 6. FindDuplicates

- Groups every report entry by digest (files, folders and the batch root) and keeps groups of size 2 or more.
- Because of passthrough, a single-child folder always "duplicates" its child (verified).
- Every digest-less entry shares the key `undefined`, so two empty folders appear as duplicates. Verified (`nested-empty-only`: all five folders form one group).
- On a file root (even a zero-byte file) the scan never settles and logs `t is not iterable` (verified: `sample-file`, `empty-file`).

fsdigest reproduces the grouping. It excludes digest-less entries, and it can flag passthrough pairs so a UI can hide "folder equals its only child" noise.

## 7. v1 bugs fsdigest does NOT replicate

| v1 behavior | fsdigest behavior |
|---|---|
| `Build()` on a missing or invalid path never resolves, and the other calls then fail or resolve empty (`Compute()` resolves `""`) (verified: `error-missing-path`) | Returns an error |
| `FindDuplicates()` on a single-file root never resolves (verified) | Returns an empty set |
| Unknown algorithm: null digests, plus one unhandled rejection per folder, root included ("Digest method not supported"; files catch the error themselves, so 3 for the 3-folder `dup-content` tree) (verified: `error-bad-algorithm`) | Error before any work starts |
| Unreadable files and children dropped silently | Excluded from the legacy digest as before, but recorded per node as `Unreadable(reason)` and counted in the result |
| Symlink cycles. v1 does not recurse forever: an ancestor cycle is expanded until the path holds as many symlink hops as the OS allows (32 on macOS: observed 2026-12-20 as 98 levels deep and 132 report lines for the `link-cycle` tree, not stored in any golden; other systems use other limits), then `Build()` resolves `false` and the digest is an artifact of that limit (verified: `link-cycle`, recorded as OS-dependent, not as a golden). A link chain such as `x → y → x` is skipped silently, exactly like a dangling link (verified: `link-chain`) | Ancestor cycles and unresolvable link chains are detected and marked `Cycle` (§1a). The digest equals the same tree with the link removed (`link-cycle-baseline`); dangling links are reported instead of silently skipped |
| `EMFILE` retried by 10 ms polling | Open files bounded by the worker count; no retry loop needed |
| `readdir` order in reports | Name-sorted |

## 8. Implementation notes

- Sort digests by byte comparison, never culture-aware.
- The combined input is the ASCII bytes of the concatenated uppercase hex strings: no separators, no trailing newline.
