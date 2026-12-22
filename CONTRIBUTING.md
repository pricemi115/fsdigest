# Contributing

## Build and test

You need a current stable Rust toolchain (`rustup`), and a POSIX shell for the
tools.

```bash
cd sources
cargo build
cargo test
```

The project version lives in the root `VERSION` file. After changing it, run
the sync tool, then check that every manifest agrees:

```bash
sources/tools/sync-version
sources/tools/sync-version --check
```

The same tool keeps the `LICENSE-MIT`, `LICENSE-APACHE` and `NOTICE` copies inside each crate folder identical to the root files, since a published crate can only contain files from its own folder. It also stamps the `fsdigest-core` dependency version in `sources/Cargo.toml`, both versions in `sources/bindings/node/package-lock.json`, every version check in the napi-generated `sources/bindings/node/index.js`, and the workspace packages' versions in `sources/Cargo.lock` (registry packages are never touched).

The tool has its own tests:

```bash
sources/tools/tests/sync-version.test.sh
```

CI runs the check and these tests first (`.github/workflows/versions.yml`), and the Rust, Node and PowerShell workflows wait for it, so a forgotten bump fails fast. To catch it before you push, install the optional pre-commit hook, which runs `sync-version --check` and stops the commit on a mismatch:

```bash
sources/tools/install-git-hooks
```

It links the hook into `.git/hooks` rather than setting `core.hooksPath`, because Git LFS keeps its own hooks there, and it stops if `core.hooksPath` is already set. It never replaces a hook it did not install. It works on macOS and Linux. The hook checks the files on disk, not what is staged, so CI remains the final check. Its tests are `sources/tools/tests/git-hooks.test.sh`; to remove the hook, delete `.git/hooks/pre-commit`.

`THIRD-PARTY-NOTICES` lists the open-source crates that end up in the shipped programs, with their license texts. Regenerate it after any change to the dependencies (build once first, so the crates are in Cargo's cache), and check it with:

```bash
node sources/tools/notices/notices.mjs
node sources/tools/notices/notices.mjs --check
cd sources/tools/notices && node --test tests/*.test.mjs
```

The Node tooling that generates and checks the golden digests needs Node 22 or newer, has no dependencies, and is tested with:

```bash
cd sources/tools/golden && node --test tests/*.test.mjs
```

The Node.js binding lives in `sources/crates/fsdigest-node` (Rust) and `sources/bindings/node` (the npm package). Build and test it with:

```bash
cd sources/bindings/node
npm ci
npm run build
npm test
```

The build needs Node 22.13 or newer for `@napi-rs/cli`. The tests run every golden through the built add-on.

The PowerShell module's tooling needs PowerShell 7.4 or newer (`pwsh`) to run the scripts. Pester (the tests) and PSScriptAnalyzer (the linter) are development-only: they are never part of the shipped module. Their exact versions are pinned in `sources/powershell/requirements.psd1`. Save them into the git-ignored `sources/powershell/.tools` folder once on a new machine, with no administrator rights and nothing installed system-wide, then lint and test:

```bash
pwsh sources/tools/setup-powershell-dev.ps1
pwsh sources/tools/test-powershell.ps1
```

To change a tool's version, edit `requirements.psd1` and rerun the setup script.

The Pester suites run the module against a real engine, so build one first. They use the newest build under `sources/target`, or the file named by `FSDIGEST_TEST_CLI`:

```bash
cargo build --manifest-path sources/Cargo.toml -p fsdigest
pwsh sources/tools/test-powershell.ps1
```

The test script also runs under Windows PowerShell 5.1, once the tools are saved (`powershell.exe -File sources\tools\test-powershell.ps1 -SkipLint`). CI runs it under 5.1 and PowerShell 7 on Windows x64 and Windows 11 Arm, and under PowerShell 7 on macOS.

To assemble the publishable module, give `stage-powershell.ps1` a folder with one engine per platform (`win-x64`, `win-arm64`, `osx-arm64` and `osx-x64`, each holding `fsdigest.exe` or `fsdigest`). It checks the versions and that each engine is built for its platform, then writes `dist/powershell/FsDigest`:

```bash
pwsh sources/tools/stage-powershell.ps1 -EngineDir ./engines
```

See `sources/fixtures/README.md` for the fixtures and how to regenerate the goldens.

## Coding standards

- Every source and script file starts with
  `SPDX-License-Identifier: MIT OR Apache-2.0` as its first line (second line
  after a shebang).
- Every file has a header comment saying what it holds and why it exists.
- Every function has a header giving its purpose, each argument's type and
  meaning, the return type and meaning, and any errors it can return.
  Public types and their public fields get a one-line description.
- Comments explain *why*, never what the code does. Don't reference plans,
  milestones or phases in code or comments.
- New logic comes with tests.
- Keep dependencies minimal. Prefer the standard library, and justify any new
  dependency in the change that adds it.

## Commits and pull requests

- Write a short imperative title and a body explaining why the change is
  needed.
- Add an entry under `[Unreleased]` in `CHANGELOG.md` for any user-visible
  change.

## License of contributions

Unless you explicitly state otherwise, any contribution intentionally
submitted for inclusion in this project, as defined in the Apache-2.0
license, is dual licensed as described in the README, without any additional
terms or conditions.
