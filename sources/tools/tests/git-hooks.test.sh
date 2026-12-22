#!/bin/sh
# SPDX-License-Identifier: MIT OR Apache-2.0
#
# Tests for tools/install-git-hooks and tools/git-hooks/pre-commit. Builds a
# throwaway git repository that holds copies of the hook and the installer and
# a stand-in sync-version, and checks what the installer links and whether the
# hook stops a commit. Exits 0 when every case passes, 1 otherwise.

set -u

GIT_CONFIG_GLOBAL=/dev/null
GIT_CONFIG_NOSYSTEM=1
export GIT_CONFIG_GLOBAL GIT_CONFIG_NOSYSTEM

here=$(cd "$(dirname "$0")" && pwd)
tools=$(cd "$here/.." && pwd)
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

# Creates a fresh git repository under $work that holds the hook, the
# installer and a stand-in sync-version.
# Arguments: $1 (int) the exit code the stand-in sync-version returns.
# Returns: nothing; sets repo to the new repository's path.
make_repo() {
    repo="$work/repo"
    rm -rf "$repo"
    mkdir -p "$repo/sources/tools/git-hooks"
    git -C "$repo" init -q
    git -C "$repo" config user.email test@example.test
    git -C "$repo" config user.name Test
    git -C "$repo" config commit.gpgsign false
    cp "$tools/install-git-hooks" "$repo/sources/tools/install-git-hooks"
    cp "$tools/git-hooks/pre-commit" "$repo/sources/tools/git-hooks/pre-commit"
    printf '#!/bin/sh\necho "stand-in sync-version $*"\nexit %s\n' "$1" > "$repo/sources/tools/sync-version"
    chmod +x "$repo/sources/tools/install-git-hooks" "$repo/sources/tools/git-hooks/pre-commit" "$repo/sources/tools/sync-version"
}

make_repo 0
"$repo/sources/tools/install-git-hooks" > /dev/null 2>&1
[ -L "$repo/.git/hooks/pre-commit" ] && [ "$(cd "$repo/.git/hooks" && cd "$(dirname "$(readlink pre-commit)")" && pwd)/pre-commit" = "$(cd "$repo/sources/tools/git-hooks" && pwd)/pre-commit" ]
report "installer links the hook into the repository's hooks folder" $?

"$repo/sources/tools/install-git-hooks" > /dev/null 2>&1
report "installer succeeds when the hook is already installed" $?

make_repo 0
printf '#!/bin/sh\nexit 0\n' > "$repo/.git/hooks/pre-commit"
chmod +x "$repo/.git/hooks/pre-commit"
"$repo/sources/tools/install-git-hooks" > /dev/null 2>&1
[ $? -eq 1 ] && [ ! -L "$repo/.git/hooks/pre-commit" ]
report "installer refuses to replace a hook it did not install" $?

make_repo 0
printf 'x\n' > "$repo/file"
git -C "$repo" add file
"$repo/sources/tools/install-git-hooks" > /dev/null 2>&1
git -C "$repo" commit -q -m first > /dev/null 2>&1
report "commit goes through when sync-version --check passes" $?

make_repo 1
printf 'x\n' > "$repo/file"
git -C "$repo" add file
"$repo/sources/tools/install-git-hooks" > /dev/null 2>&1
git -C "$repo" commit -q -m first > /dev/null 2>&1
[ $? -ne 0 ] && [ -z "$(git -C "$repo" log --oneline 2>/dev/null)" ]
report "commit is stopped when sync-version --check fails" $?

make_repo 0
printf '#!/bin/sh\necho "$*" > "%s/args"\nexit 0\n' "$work" > "$repo/sources/tools/sync-version"
printf 'x\n' > "$repo/file"
git -C "$repo" add file
"$repo/sources/tools/install-git-hooks" > /dev/null 2>&1
git -C "$repo" commit -q -m first > /dev/null 2>&1
[ "$(cat "$work/args")" = "--check" ]
report "the hook runs sync-version in check mode only" $?

make_repo 0
mkdir "$work/other" && git -C "$work/other" init -q
(cd "$work/other" && "$repo/sources/tools/install-git-hooks" > /dev/null 2>&1)
[ -L "$repo/.git/hooks/pre-commit" ] && [ ! -e "$work/other/.git/hooks/pre-commit" ]
report "installer targets the repository it belongs to, not the current folder" $?

make_repo 0
mkdir -p "$work/gone/sources/tools/git-hooks"
ln -s "$work/gone/sources/tools/git-hooks/pre-commit" "$repo/.git/hooks/pre-commit"
"$repo/sources/tools/install-git-hooks" > /dev/null 2>&1
[ -L "$repo/.git/hooks/pre-commit" ] && [ "$(readlink "$repo/.git/hooks/pre-commit")" = "$(cd "$repo" && pwd)/sources/tools/git-hooks/pre-commit" ]
report "installer re-points a link left by another checkout of this repository" $?

make_repo 0
ln -s "$work/elsewhere/other-hook" "$repo/.git/hooks/pre-commit"
"$repo/sources/tools/install-git-hooks" > /dev/null 2>&1
[ $? -eq 1 ] && [ "$(readlink "$repo/.git/hooks/pre-commit")" = "$work/elsewhere/other-hook" ]
report "installer leaves a link to some other hook alone" $?

make_repo 0
git -C "$repo" config core.hooksPath "$work/shared-hooks"
"$repo/sources/tools/install-git-hooks" > /dev/null 2>&1
[ $? -eq 1 ] && [ ! -e "$work/shared-hooks/pre-commit" ]
report "installer stops when core.hooksPath is set" $?

make_repo 1
mkdir -p "$repo/sub/dir"
printf 'x\n' > "$repo/sub/dir/file"
"$repo/sources/tools/install-git-hooks" > /dev/null 2>&1
(cd "$repo/sub/dir" && git add file && git commit -q -m first > /dev/null 2>&1)
[ $? -ne 0 ] && [ -z "$(git -C "$repo" log --oneline 2>/dev/null)" ]
report "the hook runs for a commit made from a subfolder" $?

make_repo 0
git -C "$repo" add -A
git -C "$repo" commit -q -m first --no-verify > /dev/null 2>&1
"$repo/sources/tools/install-git-hooks" > /dev/null 2>&1
git -C "$repo" worktree add -q "$work/wt" -b side > /dev/null 2>&1
[ -x "$work/wt/sources/tools/sync-version" ] || report "worktree has the tools" 1
printf '#!/bin/sh\nexit 1\n' > "$work/wt/sources/tools/sync-version"
printf 'y\n' > "$work/wt/file2"
(cd "$work/wt" && git add file2 && git commit -q -m second > /dev/null 2>&1)
[ $? -ne 0 ] && [ "$(git -C "$repo" log --oneline side | wc -l | tr -d ' ')" = "1" ]
report "the hook checks the linked worktree that is committing" $?

if [ "$failures" -ne 0 ]; then
    echo "$failures test(s) failed"
    exit 1
fi
echo "all tests passed"
