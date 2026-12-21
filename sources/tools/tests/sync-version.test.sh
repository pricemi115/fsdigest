#!/bin/sh
# SPDX-License-Identifier: MIT OR Apache-2.0
#
# Tests for tools/sync-version. Builds a throwaway repository tree, runs the
# tool against it through FSDIGEST_ROOT, and checks exit codes and file
# contents. Exits 0 when every case passes, 1 otherwise.

set -u

here=$(cd "$(dirname "$0")" && pwd)
tool="$here/../sync-version"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
failures=0

# Records one test result.
# Arguments: $1 (string) test name; $2 (int) 0 for pass, anything else for fail.
# Returns: nothing; prints the result and counts failures.
report() {
    if [ "$2" -eq 0 ]; then
        echo "ok   - $1"
    else
        echo "FAIL - $1"
        failures=$((failures + 1))
    fi
}

# Creates a fresh fake repository under $work.
# Arguments: $1 (string) contents for VERSION; $2 (string) version for Cargo.toml.
# Returns: nothing; sets FSDIGEST_ROOT for the following tool runs.
make_tree() {
    rm -rf "$work/tree"
    mkdir -p "$work/tree/sources"
    printf '%s\n' "$1" > "$work/tree/VERSION"
    cat > "$work/tree/sources/Cargo.toml" <<EOF
[workspace]
members = []

[workspace.package]
version = "$2"
edition = "2024"

[workspace.dependencies]
fsdigest-core = { path = "crates/fsdigest-core", version = "$2" }

[workspace.dependencies.other]
version = "9.9.9"
EOF
    for file in LICENSE-MIT LICENSE-APACHE NOTICE THIRD-PARTY-NOTICES; do
        printf 'root %s\n' "$file" > "$work/tree/$file"
    done
    mkdir -p "$work/tree/sources/crates/demo" "$work/tree/sources/bindings/node"
    : > "$work/tree/sources/crates/demo/Cargo.toml"
    for file in LICENSE-MIT LICENSE-APACHE NOTICE; do
        cp "$work/tree/$file" "$work/tree/sources/crates/demo/$file"
    done
    printf '{\n  "name": "demo",\n  "version": "%s",\n  "devDependencies": {\n    "x": "^9.9.9"\n  }\n}\n' "$2" \
        > "$work/tree/sources/bindings/node/package.json"
    for file in LICENSE-MIT LICENSE-APACHE NOTICE THIRD-PARTY-NOTICES; do
        cp "$work/tree/$file" "$work/tree/sources/bindings/node/$file"
    done
    mkdir -p "$work/tree/sources/powershell/FsDigest"
    printf "@{\n    RootModule        = 'Demo.psm1'\n    ModuleVersion     = '%s'\n    PowerShellVersion = '5.1'\n}\n" "$2" \
        > "$work/tree/sources/powershell/FsDigest/FsDigest.psd1"
    FSDIGEST_ROOT="$work/tree"
    export FSDIGEST_ROOT
}

make_tree "0.1.0" "0.1.0"
"$tool" --check > /dev/null 2>&1
report "check passes when versions match" $?

make_tree "0.2.0" "0.1.0"
"$tool" --check > /dev/null 2>&1
[ $? -eq 1 ]
report "check fails with exit 1 when Cargo.toml lags VERSION" $?

before=$(cat "$work/tree/sources/Cargo.toml")
"$tool" --check > /dev/null 2>&1
after=$(cat "$work/tree/sources/Cargo.toml")
[ "$before" = "$after" ]
report "check never modifies files" $?

"$tool" > /dev/null 2>&1
grep -q '^version = "0.2.0"$' "$work/tree/sources/Cargo.toml"
report "sync stamps the new version under [workspace.package]" $?

grep -q '^version = "9.9.9"$' "$work/tree/sources/Cargo.toml"
report "sync leaves other version lines untouched" $?

"$tool" --check > /dev/null 2>&1
report "check passes after sync" $?

make_tree "0.2.0" "0.1.0"
"$tool" > /dev/null 2>&1
grep -q 'fsdigest-core = { path = "crates/fsdigest-core", version = "0.2.0" }' "$work/tree/sources/Cargo.toml"
report "sync stamps the fsdigest-core dependency version" $?

make_tree "0.2.0" "0.2.0"
sed 's/^fsdigest-core = .*/fsdigest-core = { path = "crates\/fsdigest-core", version = "0.1.0" }/' "$work/tree/sources/Cargo.toml" > "$work/edit" && cp "$work/edit" "$work/tree/sources/Cargo.toml"
"$tool" --check > /dev/null 2>&1
[ $? -eq 1 ]
report "check fails when only the dependency version lags" $?

make_tree "0.1.0" "0.1.0"
sed '/^fsdigest-core = /d' "$work/tree/sources/Cargo.toml" > "$work/edit" && cp "$work/edit" "$work/tree/sources/Cargo.toml"
"$tool" --check > /dev/null 2>&1
[ $? -eq 1 ]
report "check fails when the dependency line is missing" $?

make_tree "0.1.0" "0.1.0"
printf 'changed\n' > "$work/tree/sources/crates/demo/LICENSE-MIT"
"$tool" --check > /dev/null 2>&1
[ $? -eq 1 ]
report "check fails when a license copy differs" $?
[ "$(cat "$work/tree/sources/crates/demo/LICENSE-MIT")" = "changed" ]
report "check leaves a differing license copy untouched" $?

make_tree "0.1.0" "0.1.0"
rm "$work/tree/sources/crates/demo/NOTICE"
"$tool" --check > /dev/null 2>&1
[ $? -eq 1 ]
report "check fails when a license copy is missing" $?

printf 'changed\n' > "$work/tree/sources/crates/demo/LICENSE-MIT"
rm "$work/tree/NOTICE"
"$tool" > /dev/null 2>&1
[ $? -eq 2 ]
report "exits 2 when a root license file is missing" $?
make_tree "0.1.0" "0.1.0"
printf 'changed\n' > "$work/tree/sources/crates/demo/LICENSE-MIT"
rm "$work/tree/sources/crates/demo/NOTICE"

"$tool" > /dev/null 2>&1
cmp -s "$work/tree/LICENSE-MIT" "$work/tree/sources/crates/demo/LICENSE-MIT" \
    && cmp -s "$work/tree/NOTICE" "$work/tree/sources/crates/demo/NOTICE"
report "sync restores the license copies from the root" $?

"$tool" --check > /dev/null 2>&1
report "check passes after the license copies are restored" $?

make_tree "0.2.0" "0.1.0"
"$tool" > /dev/null 2>&1
grep -q '^  "version": "0.2.0",$' "$work/tree/sources/bindings/node/package.json" \
    && grep -q '"x": "^9.9.9"' "$work/tree/sources/bindings/node/package.json"
report "sync stamps the npm package version and nothing else in it" $?

make_tree "0.1.0" "0.1.0"
sed 's/^  "version": "0.1.0",$/  "version": "0.0.9",/' "$work/tree/sources/bindings/node/package.json" > "$work/edit" \
    && cp "$work/edit" "$work/tree/sources/bindings/node/package.json"
"$tool" --check > /dev/null 2>&1
[ $? -eq 1 ]
report "check fails when the npm package version lags" $?

make_tree "0.1.0" "0.1.0"
printf '{\n  "name": "demo",\n  "version": "0.1.0"\n}\n' > "$work/tree/sources/bindings/node/package.json"
"$tool" --check > /dev/null 2>&1
[ $? -eq 1 ]
report "check fails when the npm package's version line cannot be read" $?

make_tree "0.1.0" "0.1.0"
printf 'changed\n' > "$work/tree/sources/bindings/node/THIRD-PARTY-NOTICES"
"$tool" --check > /dev/null 2>&1
[ $? -eq 1 ]
report "check fails when the npm package's notices differ" $?
"$tool" > /dev/null 2>&1
cmp -s "$work/tree/THIRD-PARTY-NOTICES" "$work/tree/sources/bindings/node/THIRD-PARTY-NOTICES"
report "sync restores the npm package's notices" $?

make_tree "0.2.0" "0.1.0"
"$tool" > /dev/null 2>&1
grep -q "^    ModuleVersion     = '0.2.0'$" "$work/tree/sources/powershell/FsDigest/FsDigest.psd1" \
    && grep -q "^    PowerShellVersion = '5.1'$" "$work/tree/sources/powershell/FsDigest/FsDigest.psd1"
report "sync stamps the PowerShell module version and nothing else in it" $?

make_tree "0.1.0" "0.1.0"
sed "s/^    ModuleVersion     = '0.1.0'$/    ModuleVersion     = '0.0.9'/" "$work/tree/sources/powershell/FsDigest/FsDigest.psd1" > "$work/edit" \
    && cp "$work/edit" "$work/tree/sources/powershell/FsDigest/FsDigest.psd1"
"$tool" --check > /dev/null 2>&1
[ $? -eq 1 ]
report "check fails when the PowerShell module version lags" $?

make_tree "0.1.0" "0.1.0"
printf "@{\n    RootModule = 'Demo.psm1'\n}\n" > "$work/tree/sources/powershell/FsDigest/FsDigest.psd1"
"$tool" --check > /dev/null 2>&1
[ $? -eq 1 ]
report "check fails when the PowerShell module's version line cannot be read" $?

make_tree "1.2" "0.1.0"
"$tool" --check > /dev/null 2>&1
[ $? -eq 2 ]
report "rejects a VERSION that is not MAJOR.MINOR.PATCH" $?

make_tree "1.2.3-beta" "0.1.0"
"$tool" > /dev/null 2>&1
[ $? -eq 2 ]
report "rejects a pre-release suffix" $?

make_tree "0.1.0" "0.1.0"
rm "$work/tree/VERSION"
"$tool" --check > /dev/null 2>&1
[ $? -eq 2 ]
report "fails with exit 2 when VERSION is missing" $?

"$tool" --bogus > /dev/null 2>&1
[ $? -eq 2 ]
report "rejects an unknown option" $?

if [ "$failures" -ne 0 ]; then
    echo "$failures test(s) failed"
    exit 1
fi
echo "all tests passed"
