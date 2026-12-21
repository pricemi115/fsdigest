# Licenses that crates do not ship

`napi` and `napi-sys` declare `license = "MIT"` but their crates contain no
license file. `napi-rs.txt` is the LICENSE file of the upstream repository,
https://github.com/napi-rs/napi-rs (file `LICENSE` on the default branch,
fetched 2026-12-20; the crates carry `license = "MIT"`, which the generator
checks before using it), reproduced as served. `notices.mjs` uses it for those two
crates. Remove an entry from `FALLBACKS` there once a crate ships its own file.
