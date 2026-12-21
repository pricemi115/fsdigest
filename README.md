# fsdigest

fsdigest computes content digests of files, folders and batches of paths. It
is the successor to
[grumptech-fs-hasher](https://www.npmjs.com/package/grumptech-fs-hasher): one
Rust hashing engine that will serve a command-line tool, an npm package, a
Swift package and app for iPhone and macOS, and a PowerShell module for
Windows.

## Status

Early 0.x. The Rust core and the `fsdigest` command-line tool work: they hash
files and folders in parallel with MD5, SHA-1, SHA-224, SHA-256, SHA-384 and
SHA-512, and reproduce the digests of grumptech-fs-hasher v1.1.2 (see
[docs/legacy-digest.md](docs/legacy-digest.md)). The command line is described
in [docs/cli.md](docs/cli.md). Current limits: no exclude or hidden-file
options, Ctrl+C is handled on macOS and Linux only, the npm package is not
published yet, and the Swift and PowerShell packages are not built yet. Install the command-line tool with
`cargo install fsdigest`; the library is the `fsdigest-core` crate. A Node.js
binding is in `sources/bindings/node`.

```bash
cd sources
cargo run --release -p fsdigest -- --dups path/to/folder
```

## Building

```bash
cd sources
cargo build
cargo test
```

See [CONTRIBUTING.md](CONTRIBUTING.md) for the coding standards and the
version-sync tool.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option. You may use, modify and redistribute this software, including
commercially, free of charge. See [NOTICE](NOTICE) for attribution details,
[CHANGELOG.md](CHANGELOG.md) for history, and [SECURITY.md](SECURITY.md) for
how to report a vulnerability.

### Contribution

Unless you explicitly state otherwise, any contribution intentionally
submitted for inclusion in this project, as defined in the Apache-2.0 license,
is dual licensed as above, without any additional terms or conditions.
