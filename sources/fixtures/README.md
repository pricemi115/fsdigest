# Fixtures

Test data that defines what fsdigest's `legacy` digest mode must produce.

The rules these files exercise are in [docs/legacy-digest.md](../../docs/legacy-digest.md).

| Path | What it is |
|---|---|
| `trees/` | Folders committed as they are. Git preserves their bytes exactly (`.gitattributes` marks them `-text`). |
| `test-trees.manifest` | Trees git cannot hold well: empty folders, symlinks, an unreadable file, a file over 1 MiB, a `.DS_Store`. Built into a scratch folder before each run. |
| `golden/` | One JSON file per case, with the results of grumptech-fs-hasher v1.1.2 for each algorithm. |
| `cli/` | The command-line tool's `--format jsonl` output for the sample tree (`sample-sha256.jsonl`, and `sample-sha256-dups.jsonl` with `--dups`), with `elapsed_ms` set to 0 and the version to `VERSION`. A contract test compares the real output with them; see [docs/cli.md](../../docs/cli.md). Change them only when the contract changes on purpose. |

## Golden files

`golden/<case>.json` holds, per algorithm (`md5`, `sha1`, `sha224`, `sha256`, `sha384`, `sha512`):

- `build`: what v1's `Build()` resolved to, or `"hang"` if it never settled.
- `digest`: the root digest in uppercase hex, `null` when v1 has none, or `"hang"`.
- `entries`: v1's report as objects (`type` `D`/`F`/`B`, `depth`, `path`, `digest`), or `"hang"`.
- `duplicates`: v1's duplicate groups (`digest`, `paths`), or `"hang"`.
- `unhandled`: messages of any unhandled rejections v1 raised.

Paths are relative to the scratch folder in which `trees/` and the manifest trees sit side by side. Cases that need a capability (symlinks, an unreadable file) say so in `requires`; a tool or test that lacks it skips the case. `fsdigestExpect` records what fsdigest must do where it deliberately differs from, or adds to, v1.

v1 lists siblings in the operating system's directory order. The golden files list them in fsdigest's order instead (folders first, then files, each by the UTF-8 bytes of the name; a batch keeps v1's order), so regenerating them on any machine gives identical bytes. A case marked `os-dependent` (an ancestor symlink cycle) records only that v1 terminates, because its digest depends on the operating system's symlink-hop limit.

## Regenerating and checking

The goldens are regenerated only on purpose. The tool needs the v1 checkout at git tag `v1.1.2`, with a clean tree and a `dist/` built after the last change to `src/` (it refuses a `dist/` older than `src/`; rebuild v1 after a fresh checkout).

```bash
node sources/tools/golden/golden.mjs --v1 /path/to/grumptech-fs-hasher
node sources/tools/golden/golden.mjs --v1 /path/to/grumptech-fs-hasher --check
```

The second form changes nothing and exits 1 if any golden differs from what v1 now produces. Run the tests with:

```bash
cd sources/tools/golden && node --test tests/*.test.mjs
```

## Manifest format

One operation per line; parent folders are created as needed.

```
dir <path>
file <path> text <content>      \n and \\ are the only escapes; no newline is added
file <path> gen <size> <seed>   <size> pseudo-random bytes
symlink <path> <target>         target stored as written
chmod <path> <octal mode>       applied last
```

`gen` bytes come from `x = (x * 1664525 + 1013904223) mod 2^32`, starting from `x = seed` and emitting `x >> 24` after each step. Any language can reproduce them.

## Constraints on fixture names

Names must not contain `;` or begin with a space, because v1's CSV report cannot represent them unambiguously. Keep names in Unicode NFC. Finder can add a `.DS_Store` to a folder you browse; the tools copy `trees/` without any `.DS_Store`, so a stray one never changes a result.
