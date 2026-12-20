// SPDX-License-Identifier: MIT OR Apache-2.0

//! The command-line output contract: JSON lines checked against committed
//! goldens, progress records, duplicate records and cancellation.
//!
//! The goldens in `fixtures/cli` pin the record shapes and field order that
//! other programs (the PowerShell module, scripts) parse. Their digests, v1
//! report lines and duplicate groups equal the v1-derived goldens in
//! `fixtures/golden`, which `fsdigest-core`'s golden test checks the engine
//! against.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// Returns a folder under `sources/fixtures`.
///
/// # Arguments
/// * `name` (`&str`): the path below `fixtures`.
///
/// # Returns
/// `PathBuf`: the folder or file.
fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(name)
}

/// Copies a folder, leaving out `.DS_Store` files that Finder may have added.
///
/// # Arguments
/// * `from` (`&Path`): the folder to copy.
/// * `to` (`&Path`): the destination, created if needed.
///
/// # Returns
/// `()`: the copy exists on return.
fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        if entry.file_name() == ".DS_Store" {
            continue;
        }
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// Runs the binary inside a scratch copy of the sample tree, so reported paths
/// are relative (`sample/...`) and the same on every machine.
///
/// # Arguments
/// * `args` (`&[&str]`): the arguments; the path to hash is `sample`.
///
/// # Returns
/// `Output`: exit status and captured streams.
fn run_in_sample(args: &[&str]) -> Output {
    let scratch = tempfile::tempdir().unwrap();
    copy_tree(&fixture("trees/sample"), &scratch.path().join("sample"));
    Command::new(env!("CARGO_BIN_EXE_fsdigest"))
        .current_dir(scratch.path())
        .args(args)
        .output()
        .unwrap()
}

/// Masks what differs between runs and releases: `elapsed_ms` becomes 0 and
/// the tool version becomes `VERSION`.
///
/// # Arguments
/// * `text` (`&str`): JSON lines.
///
/// # Returns
/// `String`: the same lines with `"elapsed_ms":0` and `"version":"VERSION"`.
fn mask_elapsed(text: &str) -> String {
    let versioned = format!("\"version\":\"{}\"", env!("CARGO_PKG_VERSION"));
    let text = text.replace(&versioned, "\"version\":\"VERSION\"");
    let key = "\"elapsed_ms\":";
    let mut out = String::new();
    for line in text.split_inclusive('\n') {
        match line.find(key) {
            Some(at) => {
                let start = at + key.len();
                let digits = line[start..].bytes().take_while(u8::is_ascii_digit).count();
                out.push_str(&line[..start]);
                out.push('0');
                out.push_str(&line[start + digits..]);
            }
            None => out.push_str(line),
        }
    }
    out
}

/// The default JSON lines for the sample tree match the checked-in golden.
#[test]
fn jsonl_matches_the_golden() {
    let output = run_in_sample(&["--format", "jsonl", "sample"]);
    assert_eq!(output.status.code(), Some(0));
    let golden = fs::read_to_string(fixture("cli/sample-sha256.jsonl")).unwrap();
    let actual = mask_elapsed(&String::from_utf8(output.stdout).unwrap());
    assert_eq!(actual, golden);
    assert!(output.stderr.is_empty());
}

/// With `--dups` the duplicate records follow the entries, before the summary.
#[test]
fn jsonl_with_dups_matches_the_golden() {
    let output = run_in_sample(&["--format", "jsonl", "--dups", "sample"]);
    assert_eq!(output.status.code(), Some(0));
    let golden = fs::read_to_string(fixture("cli/sample-sha256-dups.jsonl")).unwrap();
    let actual = mask_elapsed(&String::from_utf8(output.stdout).unwrap());
    assert_eq!(actual, golden);
}

/// `--progress` writes JSON records to standard error and ends at the totals;
/// standard output is unchanged by it.
#[test]
fn progress_records_go_to_stderr() {
    let plain = run_in_sample(&["--format", "jsonl", "sample"]);
    let with = run_in_sample(&["--format", "jsonl", "--progress", "sample"]);
    assert_eq!(with.status.code(), Some(0));
    assert_eq!(
        mask_elapsed(&String::from_utf8(with.stdout).unwrap()),
        mask_elapsed(&String::from_utf8(plain.stdout).unwrap())
    );
    let text = String::from_utf8(with.stderr).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert!(!lines.is_empty());
    assert!(
        lines
            .iter()
            .all(|l| l.starts_with(r#"{"type":"progress","files_done":"#))
    );
    assert_eq!(
        *lines.last().unwrap(),
        r#"{"type":"progress","files_done":6,"files_total":6,"bytes_done":16498,"bytes_total":16498}"#
    );
}

/// The tree listing gets a duplicates section, and says so when there are none.
#[test]
fn tree_listing_with_dups() {
    let output = run_in_sample(&["--dups", "sample"]);
    assert_eq!(output.status.code(), Some(0));
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("\nDuplicates:\n"), "{text}");
    assert!(text.contains("(a folder repeating its only child)"));
    assert!(text.contains("  sample/folder-a/folder-b-copy\n"));

    let scratch = tempfile::tempdir().unwrap();
    fs::write(scratch.path().join("a"), "a").unwrap();
    fs::write(scratch.path().join("b"), "b").unwrap();
    let none = Command::new(env!("CARGO_BIN_EXE_fsdigest"))
        .args(["--dups", scratch.path().to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        String::from_utf8(none.stdout)
            .unwrap()
            .ends_with("\nDuplicates: none\n")
    );
}

/// File names that hold terminal escape sequences or newlines cannot reach the
/// terminal through the listing or the error text, and cannot fake extra
/// lines; JSON lines escape them too.
#[cfg(unix)]
#[test]
fn hostile_names_are_neutralized() {
    let scratch = tempfile::tempdir().unwrap();
    let dir = scratch.path().join("esc");
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("red\u{1b}[31mINJECT"), "x").unwrap();
    fs::write(dir.join("fake\n00  forged-line"), "y").unwrap();
    fs::write(dir.join("title\u{1b}]0;PWNED\u{7}"), "z").unwrap();
    fs::write(dir.join("csi\u{9b}31m"), "c").unwrap();
    fs::write(dir.join("sep\u{2028}x\u{202e}y"), "s").unwrap();
    fs::write(dir.join("bs\\u{1b}x"), "b").unwrap();
    let run = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_fsdigest"))
            .args(args)
            .arg(&dir)
            .output()
            .unwrap();
        String::from_utf8(output.stdout).unwrap()
    };

    let listing = run(&["--dups"]);
    assert!(
        !listing.contains('\u{1b}') && !listing.contains('\u{7}'),
        "{listing:?}"
    );
    for raw in ['\u{9b}', '\u{2028}', '\u{202e}'] {
        assert!(!listing.contains(raw), "{listing:?}");
    }
    assert_eq!(listing.lines().count(), 9, "{listing:?}");
    assert!(listing.contains("red\\u{1b}[31mINJECT"));
    assert!(listing.contains("csi\\u{9b}31m"));
    assert!(listing.contains("bs\\\\u{1b}x"));

    let json = run(&["--format", "jsonl"]);
    for raw in ['\u{1b}', '\u{9b}', '\u{2028}', '\u{202e}'] {
        assert!(!json.contains(raw), "{json:?}");
    }
    assert!(json.contains("csi\\u009b31m") && json.contains("sep\\u2028x\\u202ey"));
    assert_eq!(json.lines().count(), 9);

    let missing = Command::new(env!("CARGO_BIN_EXE_fsdigest"))
        .arg("no\u{1b}[31msuch")
        .output()
        .unwrap();
    let text = String::from_utf8(missing.stderr).unwrap();
    assert!(
        !text.contains('\u{1b}') && text.contains("no\\u{1b}[31msuch"),
        "{text:?}"
    );

    let json_error = Command::new(env!("CARGO_BIN_EXE_fsdigest"))
        .args(["--format", "jsonl", "--bad\u{9b}31m"])
        .output()
        .unwrap();
    let text = String::from_utf8(json_error.stderr).unwrap();
    assert!(
        !text.contains('\u{9b}') && text.contains("\\u009b"),
        "{text:?}"
    );
}

/// v1's exact report cannot carry duplicates, so asking for both is a usage error.
#[test]
fn dups_with_csv_legacy_is_refused() {
    let output = run_in_sample(&["--format", "csv-legacy", "--dups", "sample"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
}

/// A single-file root has no duplicates and is not an error (v1 never finished).
#[test]
fn single_file_has_no_duplicates() {
    let output = run_in_sample(&[
        "--format",
        "jsonl",
        "--dups",
        "sample/folder-c/pirate_ipsum.txt",
    ]);
    assert_eq!(output.status.code(), Some(0));
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(!text.contains("\"type\":\"duplicate\""));
    assert!(text.contains("\"type\":\"summary\""));
}

/// A process started with Ctrl+C ignored (as a shell does for a background
/// job) keeps ignoring it: the run finishes normally.
#[cfg(unix)]
#[test]
fn ignored_ctrl_c_stays_ignored() {
    use std::io::{BufRead, BufReader, Read};
    use std::process::Stdio;

    let scratch = tempfile::tempdir().unwrap();
    let big = scratch.path().join("big");
    fs::File::create(&big).unwrap().set_len(128 << 20).unwrap();

    let mut child = Command::new("sh")
        .args([
            "-c",
            "trap '' INT; exec \"$0\" --progress --alg sha512 --format jsonl \"$1\"",
        ])
        .arg(env!("CARGO_BIN_EXE_fsdigest"))
        .arg(&big)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stderr = BufReader::new(child.stderr.take().unwrap());
    let mut first = String::new();
    stderr.read_line(&mut first).unwrap();
    assert!(first.starts_with(r#"{"type":"progress""#), "{first}");

    let sent = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(sent.success());

    let mut rest = String::new();
    stderr.read_to_string(&mut rest).unwrap();
    let mut stdout = String::new();
    child
        .stdout
        .take()
        .unwrap()
        .read_to_string(&mut stdout)
        .unwrap();
    assert_eq!(child.wait().unwrap().code(), Some(0), "{rest}");
    assert!(stdout.contains(r#""type":"summary""#));
    assert!(!rest.contains("cancelled"));
}

/// Ctrl+C during hashing cancels: exit 130, a `cancelled` error record on
/// standard error, and nothing on standard output.
#[cfg(unix)]
#[test]
fn ctrl_c_cancels_with_130() {
    use std::io::{BufRead, BufReader, Read};
    use std::process::Stdio;

    let scratch = tempfile::tempdir().unwrap();
    let big = scratch.path().join("big");
    fs::File::create(&big).unwrap().set_len(4 << 30).unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_fsdigest"))
        .args(["--progress", "--alg", "sha512", "--format", "jsonl"])
        .arg(&big)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stderr = BufReader::new(child.stderr.take().unwrap());
    let mut first = String::new();
    stderr.read_line(&mut first).unwrap();
    assert!(first.starts_with(r#"{"type":"progress""#), "{first}");

    let sent = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(sent.success());

    let mut rest = String::new();
    stderr.read_to_string(&mut rest).unwrap();
    let mut stdout = String::new();
    child
        .stdout
        .take()
        .unwrap()
        .read_to_string(&mut stdout)
        .unwrap();
    let status = child.wait().unwrap();
    assert_eq!(status.code(), Some(130), "{rest}");
    assert!(
        rest.contains(r#"{"type":"error","code":"cancelled","message":"cancelled","path":null}"#),
        "{rest}"
    );
    assert!(stdout.is_empty());
}
