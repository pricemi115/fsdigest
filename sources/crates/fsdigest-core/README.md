# fsdigest-core

The hashing engine behind [fsdigest](https://github.com/pricemi115/fsdigest).
It builds a tree of the files and folders under one path or a batch of paths,
hashes every file in parallel (MD5, SHA-1, SHA-224, SHA-256, SHA-384 or
SHA-512), and combines the digests with the rule used by
[grumptech-fs-hasher](https://www.npmjs.com/package/grumptech-fs-hasher)
v1.1.2: a folder's digest is the hash of its children's sorted digests, so
names and folder structure never change a digest.

```rust
use std::path::Path;
use fsdigest_core::{build_single, Cancel, NoProgress, Options};

fn main() -> Result<(), fsdigest_core::Error> {
    let options = Options::default();
    let mut tree = build_single(Path::new("some/folder"), &options)?;
    let root = tree.compute(&options, &NoProgress, &Cancel::new())?;
    println!("{}", root.map_or("(none)".to_string(), |d| d.to_string()));
    Ok(())
}
```

## Status

Early 0.x release: the API may change between 0.x versions. Current limits:
only the legacy digest mode exists, there are no exclude or hidden-file
options, and Windows is untested.

Symbolic links to folders are followed and counted each time they are
reached, so a few links can expand into billions of nodes. Set
`Options::max_nodes` when scanning folders you do not trust. See
[SECURITY.md](https://github.com/pricemi115/fsdigest/blob/main/SECURITY.md)
for the full list of cautions. A digest tells you that content matches; it is
not a signature, and MD5 and SHA-1 are not safe against deliberate collisions.

The tests and fixtures live in the repository, not in this package.

## License

Licensed under either of Apache License, Version 2.0 or the MIT license at
your option.
