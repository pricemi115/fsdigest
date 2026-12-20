# fsdigest

A command-line tool that computes content digests of files, folders and
batches of paths. It is the successor to
[grumptech-fs-hasher](https://www.npmjs.com/package/grumptech-fs-hasher) and
reproduces its digests (v1.1.2), with parallel hashing, progress and
cancellation.

```bash
cargo install fsdigest
fsdigest path/to/folder
fsdigest --alg sha512 --format jsonl --dups path/to/folder
```

Options: `--alg md5|sha1|sha224|sha256|sha384|sha512`,
`--format tree|jsonl|csv-legacy`, `--dups`, `--progress`, `--max-nodes <n>`,
`--version` and `--help`. The full reference, including the JSON lines
format and exit codes, is in
[docs/cli.md](https://github.com/pricemi115/fsdigest/blob/main/docs/cli.md).

Names and folder structure never change a digest, so two folders with the
same file contents under different names have the same digest. See
[docs/legacy-digest.md](https://github.com/pricemi115/fsdigest/blob/main/docs/legacy-digest.md)
for the rule.

## Status

Early 0.x release. Current limits: only the legacy digest mode exists, there
are no exclude or hidden-file options, Ctrl+C is handled on macOS and Linux
only, and Windows is untested. A build made with `cargo install` reports its
build as `dev`.

Symbolic links to folders are followed and counted each time they are
reached; `--max-nodes` (default 5,000,000) stops a few links from expanding
into billions of entries. Use `--format jsonl` for trees you do not trust,
since the default listing and JSON lines escape hostile file names and
`csv-legacy` does not. A digest tells you that content matches; it is not a
signature, and MD5 and SHA-1 are not safe against deliberate collisions. See
[SECURITY.md](https://github.com/pricemi115/fsdigest/blob/main/SECURITY.md).

## License

Licensed under either of Apache License, Version 2.0 or the MIT license at
your option.
