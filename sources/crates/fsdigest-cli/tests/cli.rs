// SPDX-License-Identifier: MIT OR Apache-2.0

//! End-to-end tests that run the built `fsdigest` binary.

#[cfg(unix)]
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// The SHA-256 root digest of the sample tree, as v1 computes it.
const SAMPLE_SHA256: &str = "DDFD566C785BC239259C1371D4FD88F4CABFE601E1D89B23156410BD13051F8F";

/// Returns the committed sample tree.
///
/// # Returns
/// `PathBuf`: `sources/fixtures/trees/sample`.
fn sample() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/trees/sample")
}

/// Runs the binary.
///
/// # Arguments
/// * `args` (`&[&str]`): the arguments.
///
/// # Returns
/// `Output`: exit status and captured streams.
fn fsdigest(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fsdigest"))
        .args(args)
        .output()
        .unwrap()
}

/// Captures standard output as text.
///
/// # Arguments
/// * `output` (`&Output`): a finished process.
///
/// # Returns
/// `String`: its standard output.
fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

/// The default listing starts with the root digest and exits 0.
#[test]
fn tree_listing_of_the_sample() {
    let output = fsdigest(&[sample().to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(0));
    let text = stdout(&output);
    assert!(text.starts_with(SAMPLE_SHA256), "{text}");
    assert_eq!(text.lines().count(), 11);
}

/// The JSON lines end with a summary holding the same root digest.
#[test]
fn jsonl_summary_has_the_root_digest() {
    let output = fsdigest(&["--format", "jsonl", sample().to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(0));
    let text = stdout(&output);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 13);
    assert!(lines[0].starts_with(r#"{"type":"header","schema":1"#));
    assert!(lines[12].contains(&format!(r#""root_digest":"{SAMPLE_SHA256}""#)));
    assert!(lines[12].contains(r#""files":6,"dirs":5"#));
}

/// The CSV format reproduces v1's lines: the root digest and the depth indent.
#[test]
fn csv_legacy_has_v1_line_format() {
    let output = fsdigest(&["--format=csv-legacy", sample().to_str().unwrap()]);
    let text = stdout(&output);
    let first = text.lines().next().unwrap();
    assert!(first.starts_with("(D);>") && first.ends_with(&format!(";{SAMPLE_SHA256}")));
    assert!(text.lines().any(|l| l.starts_with("(F);>   ")));
    assert!(text.ends_with('\n'));
}

/// Another algorithm changes the digest length.
#[test]
fn algorithm_option() {
    let output = fsdigest(&[
        "--alg",
        "md5",
        "--format",
        "jsonl",
        sample().to_str().unwrap(),
    ]);
    assert!(stdout(&output).contains(r#""algorithm":"md5""#));
    let output = fsdigest(&["--alg", "SHA512", sample().to_str().unwrap()]);
    let text = stdout(&output);
    assert_eq!(text.split_whitespace().next().unwrap().len(), 128);
}

/// Two paths are hashed as a batch, listed under a `(B)` root.
#[test]
fn several_paths_make_a_batch() {
    let one = sample().join("folder-c");
    let two = sample().join("folder-a/folder-b/bacon_ipsum.txt");
    let output = fsdigest(&[
        "--format",
        "csv-legacy",
        one.to_str().unwrap(),
        two.to_str().unwrap(),
    ]);
    let text = stdout(&output);
    assert!(text.starts_with("(B);>"), "{text}");
    assert_eq!(text.lines().count(), 4);
}

/// `--version` prints the version and build; `--help` prints usage.
#[test]
fn version_and_help() {
    let version = stdout(&fsdigest(&["--version"]));
    let expected = concat!("fsdigest ", env!("CARGO_PKG_VERSION"), " (build ");
    assert!(version.starts_with(expected), "{version}");
    let help = fsdigest(&["--help"]);
    assert_eq!(help.status.code(), Some(0));
    assert!(stdout(&help).contains("Usage: fsdigest"));
}

/// A missing path exits 2, with a JSON error record on stderr for `jsonl`
/// and plain text otherwise; nothing goes to stdout.
#[test]
fn missing_path_is_a_fatal_error() {
    let output = fsdigest(&["--format", "jsonl", "/definitely/not/here"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(
        error.starts_with(r#"{"type":"error","code":"not_found""#),
        "{error}"
    );
    let plain = fsdigest(&["/definitely/not/here"]);
    assert_eq!(plain.status.code(), Some(2));
    assert!(
        String::from_utf8(plain.stderr)
            .unwrap()
            .starts_with("fsdigest: ")
    );
}

/// A batch with several unusable roots writes one error record for each, in
/// the order given, then exits 2 without writing anything to stdout.
#[test]
fn every_bad_root_of_a_batch_is_reported() {
    let sample = sample();
    let output = fsdigest(&[
        "--format",
        "jsonl",
        "--",
        "/definitely/not/here-1",
        sample.to_str().unwrap(),
        "/definitely/not/here-2",
    ]);
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let errors = String::from_utf8(output.stderr).unwrap();
    let lines: Vec<&str> = errors.lines().collect();
    assert_eq!(lines.len(), 2, "{errors}");
    assert!(lines[0].contains(r#""code":"not_found""#) && lines[0].contains("here-1"));
    assert!(lines[1].contains(r#""code":"not_found""#) && lines[1].contains("here-2"));
    let plain = fsdigest(&["/definitely/not/here-1", "/definitely/not/here-2"]);
    let text = String::from_utf8(plain.stderr).unwrap();
    assert_eq!(text.lines().count(), 2, "{text}");
}

/// An empty path is not found, and a link to nothing is a readable-path error
/// with the `io` code, not `not_found`.
#[cfg(unix)]
#[test]
fn empty_and_dangling_roots() {
    let empty = fsdigest(&["--format", "jsonl", ""]);
    assert_eq!(empty.status.code(), Some(2));
    assert!(
        String::from_utf8(empty.stderr)
            .unwrap()
            .contains(r#""code":"not_found""#)
    );
    let dir = tempfile::tempdir().unwrap();
    let link = dir.path().join("dangling");
    std::os::unix::fs::symlink("nowhere", &link).unwrap();
    let output = fsdigest(&["--format", "jsonl", link.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(2));
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(
        error.contains(r#""code":"io""#) && error.contains("broken link"),
        "{error}"
    );
}

/// A link back to an ancestor is reported and makes the exit status 1, while
/// the rest of the tree is still hashed.
#[cfg(unix)]
#[test]
fn link_loop_exits_1() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("a")).unwrap();
    fs::write(dir.path().join("a/f.txt"), "f").unwrap();
    std::os::unix::fs::symlink("..", dir.path().join("a/up")).unwrap();
    let output = fsdigest(&["--format", "jsonl", dir.path().to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(1));
    let text = stdout(&output);
    assert!(
        text.contains(r#""status":"cycle","reason":"ancestor","legacy_csv":null"#),
        "{text}"
    );
    assert!(text.contains(r#""files":1"#) && text.contains(r#""unreadable":1"#));
}

/// A pipe in a folder is skipped without an error and without exit status 1.
#[cfg(unix)]
#[test]
fn pipe_is_skipped_quietly() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("f.txt"), "f").unwrap();
    let made = Command::new("mkfifo").arg(dir.path().join("pipe")).status();
    if !made.is_ok_and(|status| status.success()) {
        return;
    }
    let output = fsdigest(&["--format", "jsonl", dir.path().to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(0));
    assert!(
        stdout(&output)
            .contains(r#""status":"skipped","reason":"not a file or folder","legacy_csv":null"#)
    );
}

/// A batch lists each element with its full path in the default listing.
///
/// The listing always separates path parts with `/`, so the expected text is
/// written that way on Windows too.
#[test]
fn batch_listing_shows_full_element_paths() {
    let one = sample().join("folder-c");
    let two = sample().join("folder-a/folder-b/bacon_ipsum.txt");
    let text = stdout(&fsdigest(&[one.to_str().unwrap(), two.to_str().unwrap()]));
    let shown = |path: &Path| path.display().to_string().replace('\\', "/");
    assert!(text.contains(&format!("{}/", shown(&one))), "{text}");
    assert!(text.contains(&shown(&two)), "{text}");
}

/// A tree over `--max-nodes` is refused before any hashing, with the
/// `too_large` code and the way to raise the limit; `0` removes the limit.
#[test]
fn max_nodes_limit() {
    let path = sample();
    let path = path.to_str().unwrap();
    let refused = fsdigest(&["--format", "jsonl", "--max-nodes", "5", path]);
    assert_eq!(refused.status.code(), Some(2));
    assert!(refused.stdout.is_empty());
    let error = String::from_utf8(refused.stderr).unwrap();
    assert!(error.contains(r#""code":"too_large""#), "{error}");
    assert!(
        error.contains("more than 5 files and folders") && error.contains("--max-nodes"),
        "{error}"
    );

    assert_eq!(
        fsdigest(&["--max-nodes", "11", path]).status.code(),
        Some(0)
    );
    assert_eq!(
        fsdigest(&["--max-nodes", "10", path]).status.code(),
        Some(2)
    );
    assert_eq!(fsdigest(&["--max-nodes=0", path]).status.code(), Some(0));
}

/// Usage mistakes exit 2.
#[test]
fn usage_errors_exit_2() {
    for args in [
        &[][..],
        &["--alg", "bogus", "x"],
        &["--format", "xml", "x"],
        &["--nope", "x"],
    ] {
        let output = fsdigest(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(output.stdout.is_empty());
    }
}

/// An unreadable file exits 1, still prints everything else, and says why.
/// Skipped where files cannot be made unreadable or the user can read anything.
#[cfg(unix)]
#[test]
fn unreadable_file_exits_1() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("ok.txt"), "ok").unwrap();
    let secret = dir.path().join("secret.txt");
    fs::write(&secret, "s").unwrap();
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::File::open(&secret).is_ok() {
        return;
    }
    let output = fsdigest(&["--format", "jsonl", dir.path().to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(1));
    let text = stdout(&output);
    assert!(
        text.contains(r#""status":"unreadable","reason":"permission denied","legacy_csv":null"#)
    );
    assert!(text.contains(r#""unreadable":1"#));
}
