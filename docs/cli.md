# The `fsdigest` command line

```
fsdigest [--alg md5|sha1|sha224|sha256|sha384|sha512]
         [--format tree|jsonl|csv-legacy] [--progress] [--dups]
         [--max-nodes <n>] [--] <path>...
fsdigest --version
fsdigest --help
```

One path is hashed as itself. Two or more paths are hashed together as a batch, as grumptech-fs-hasher v1 does. Names and folder structure never change a digest; see [legacy-digest.md](legacy-digest.md) for the rule.

Options may be written `--alg sha512` or `--alg=sha512`. `--` ends the options, so a path may start with a dash. `--version` prints `fsdigest <version> (build <build>)`.

## Options

| Option | Meaning |
|---|---|
| `--alg <name>` | `md5`, `sha1`, `sha224`, `sha256` (default), `sha384` or `sha512`. Case does not matter. |
| `--format <name>` | `tree` (default), `jsonl` or `csv-legacy`. |
| `--dups` | Also list files and folders that share a digest. Not allowed with `csv-legacy`, which is v1's exact report. |
| `--progress` | Write progress records to standard error. Any format. |
| `--max-nodes <n>` | Give up if the paths hold more than `n` files and folders (default 5,000,000; `0` means no limit). Links to folders are followed and counted every time they are reached, so a small tree of links can stand for billions of entries; the limit stops that before it uses up the machine. A build that runs into the limit fails with the `too_large` error and no output. |

## Formats

- **`tree`**: the digest, then an indented tree of names. Folders end in `/`. A node that was not read normally is followed by its status in brackets. With `--dups`, a `Duplicates:` section follows the tree. File names can hold anything, so control characters, line and paragraph separators and text-direction overrides in names are shown as `\u{1b}`-style escapes (and a backslash is doubled, so the escapes are unambiguous); a hostile name cannot drive the terminal or fake extra lines. `jsonl` escapes the same characters as `\uXXXX`. The same applies to the text of error messages.
- **`csv-legacy`**: v1's report, byte for byte, with names written exactly as they are. This format is for machines; a file name that holds a newline or an escape sequence is written as it is, as v1 does, so do not show it on a terminal and do not trust its line structure for untrusted trees. Use `jsonl` for those. `(D|F|B);>` + one space per depth + path + `;` + digest (`undefined` when there is none) + a newline after every line. The only difference from v1 is the documented sibling order.
- **`jsonl`**: one JSON object per line on standard output, described below. This is the interface other programs, such as the PowerShell module, should use.

Paths in every format are written with `/`, on every platform. A name that is not valid text is shown with `\u{fffd}` in its place, so two such names can look alike; the digests are not affected. The root path is printed as given. Siblings are listed folders first, then files, each by the UTF-8 bytes of the name; the elements of a batch keep the order given, folders first.

## JSON lines (`--format jsonl`)

Every record has a `type`. Field order is fixed. `digest`, `reason`, `legacy_csv` and `path` can be `null`.

| `type` | When | Fields |
|---|---|---|
| `header` | First line | `schema` (integer, currently 1), `version`, `algorithm`, `mode` (`legacy`) |
| `entry` | One per node, pre-order | `kind` (`file`, `dir` or `batch`), `path`, `depth`, `size` (bytes; 0 for folders), `digest` (uppercase hex, or `null`), `status`, `reason`, `legacy_csv` |
| `duplicate` | With `--dups`, after the entries | `digest`, `paths` (in tree order), `passthrough` |
| `summary` | Last line | `root_digest`, `files`, `dirs`, `bytes`, `unreadable`, `elapsed_ms` |

`status` is one of:

| `status` | `reason` | Meaning |
|---|---|---|
| `ok` | `null` | Read normally. |
| `unreadable` | the cause, such as `permission denied` or `broken link` | Could not be read. It has no digest and is left out of its folder's digest, as in v1. |
| `cycle` | `ancestor` or `link chain` | A symbolic link back to one of its own ancestor folders, or a chain of links that never resolves. It is not followed. |
| `skipped` | `not a file or folder` | A pipe, socket or device. Ignored without complaint, as in v1; it does not affect the exit status. |

`legacy_csv` holds the node's exact v1 report line without the newline, or `null` for nodes v1 would not list: `skipped` nodes, `cycle` nodes, and `unreadable` nodes found while the tree was being built (v1 drops those silently). A file that was readable when found but failed while being hashed (deleted meanwhile, or a read error) is `unreadable` with a line ending in `undefined`, as in v1. A consumer that wants v1's report concatenates the non-null values with newlines.

A `duplicate` group contains two or more nodes with the same digest, folders and the batch root included; nodes without a digest are never grouped, and a single file has no groups. `passthrough` is `true` when the match is only a folder repeating its sole child (the legacy rule gives such a folder its child's digest), so a viewer can hide the noise; it is `false` when at least two members are not such folders.

### Standard error

With `--progress`, standard error carries lines like:

```json
{"type":"progress","files_done":120,"files_total":5000,"bytes_done":734003,"bytes_total":98304000}
```

At most about four a second, the first as soon as hashing starts and the last when it finishes. `files_total` and `bytes_total` count the readable files found before hashing began. `files_done` counts every file finished, readable or not, so it ends equal to `files_total` unless the run is cancelled; `bytes_done` counts bytes actually read, so it ends short of or past `bytes_total` if a file failed or changed size. The numbers never go backwards. Read standard error while the tool runs: a reader that never drains it will stall hashing once the pipe fills.

Each fatal error is one line; a batch with several unusable roots writes one per root:

```json
{"type":"error","code":"not_found","message":"…","path":"…"}
```

`code` is `not_found` (a root does not exist), `io` (a root exists but cannot be used), `usage` (a bad command line), `too_large` (more files and folders than `--max-nodes`) or `cancelled`. `path` is `null` when no path applies. If several roots of a batch cannot be used, the tool writes one error line for each, in the order given, and hashes nothing, because a digest of only some of the roots would be a different digest; read every line on standard error, not just the first. A folder that opens but fails partway through the build is found later, and only the first such failure is reported. With `--format` other than `jsonl`, errors are plain text: `fsdigest: <message>`.

## Exit status

| Code | Meaning |
|---|---|
| 0 | Success. |
| 1 | Finished, but some nodes were unreadable or were links the tool refused to follow in a loop. |
| 2 | Usage error or fatal error. |
| 130 | Cancelled with Ctrl+C during hashing. Nothing is written to standard output. |

A closed output pipe (`fsdigest … | head -1`) is not an error: the status is what it would have been.

Ctrl+C is handled on macOS and Linux only while files are being hashed. Then the run stops, writes the `cancelled` record and exits 130. Before hashing (while the folders are being listed) and while output is being written, Ctrl+C has its usual effect and ends the process by the signal, with no record and no exit code of its own. A process started with Ctrl+C ignored, as a shell does for a background job, keeps ignoring it. On Windows Ctrl+C always ends the process immediately.

## Schema rules

- Adding a field to a record, or a new record `type`, keeps `schema`. Readers must ignore fields and record types they do not know.
- Renaming or removing a field, or changing what a value means, increases `schema`.
- The sample tree's output is checked in as `sources/fixtures/cli/*.jsonl`, and a test compares the program's output with it.
