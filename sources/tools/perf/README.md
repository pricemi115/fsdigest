# Performance comparison

Times grumptech-fs-hasher v1 against `fsdigest` on a large generated tree.

```bash
cd sources && cargo build --release
node tools/perf/perf.mjs generate /path/to/perf-tree          # 50,000 files, about 2 GB
node tools/perf/perf.mjs compare /path/to/perf-tree --v1 /path/to/grumptech-fs-hasher
```

`generate` accepts `--files` and `--bytes`. `compare` accepts `--bin` (default `target/release/fsdigest`), `--runs` (default 3) and `--alg` (default `sha256`). It refuses to report if the two tools disagree on the root digest. See the header of `perf.mjs` for what is and is not measured. Run the tests with `cd sources/tools/perf && node --test tests/*.test.mjs`.
