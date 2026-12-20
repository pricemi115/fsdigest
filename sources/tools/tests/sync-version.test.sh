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

[workspace.dependencies.other]
version = "9.9.9"
EOF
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
