// SPDX-License-Identifier: MIT OR Apache-2.0

//! Runs every golden file against the engine.
//!
//! The goldens in `sources/fixtures/golden` hold what grumptech-fs-hasher
//! v1.1.2 produced, plus what fsdigest must do where it deliberately differs.
//! For each case and algorithm this builds the same trees the golden tool
//! used, then compares the root digest, every report entry and the CSV text.

mod support;

use std::fs;
use std::path::{Path, PathBuf};

use fsdigest_core::{
    Algorithm, Cancel, Error, NoProgress, NodeKind, NodeStatus, Options, build_batch, build_single,
};
use support::json::{self, Value};
use support::manifest;

/// Returns the fixtures folder.
///
/// # Returns
/// `PathBuf`: `sources/fixtures`, located from this crate's manifest.
fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

/// Copies a folder tree, leaving out Finder's `.DS_Store` files, which would
/// change a digest.
///
/// # Arguments
/// * `from` (`&Path`): the folder to copy.
/// * `to` (`&Path`): the destination, created if missing.
///
/// # Returns
/// `()`: the copy exists on return. Panics on I/O errors, which fail the test.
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

/// Describes a node status in the golden files' wording.
///
/// # Arguments
/// * `status` (`&NodeStatus`): the status.
///
/// # Returns
/// `String`: `ok`, `unreadable (reason)`, `cycle (ancestor)` or `cycle (link chain)`.
fn describe(status: &NodeStatus) -> String {
    match status.reason() {
        None => status.name().to_string(),
        Some(reason) => format!("{} ({reason})", status.name()),
    }
}

/// Tells whether a status meets an expectation from a golden file.
///
/// A bare `unreadable` accepts any reason.
///
/// # Arguments
/// * `expected` (`&str`): the expectation text.
/// * `status` (`&NodeStatus`): the actual status.
///
/// # Returns
/// `bool`: true if they agree.
fn status_matches(expected: &str, status: &NodeStatus) -> bool {
    let actual = describe(status);
    actual == expected || (expected == "unreadable" && matches!(status, NodeStatus::Unreadable(_)))
}

/// Reads an expected digest field.
///
/// # Arguments
/// * `value` (`Option<&Value>`): a string or `null`.
///
/// # Returns
/// `Option<String>`: the digest text, or `None` for `null`.
fn digest_field(value: Option<&Value>) -> Option<String> {
    value.and_then(Value::as_str).map(str::to_string)
}

/// Runs one case and records any disagreements.
///
/// # Arguments
/// * `name` (`&str`): the case name.
/// * `doc` (`&Value`): the parsed golden.
/// * `digest_of` (`&dyn Fn(&str, &str) -> Option<String>`): looks up another
///   case's expected digest for an algorithm.
/// * `failures` (`&mut Vec<String>`): where disagreements are appended.
///
/// # Returns
/// `()`: failures are recorded in `failures`.
fn run_case(
    name: &str,
    doc: &Value,
    digest_of: &dyn Fn(&str, &str) -> Option<String>,
    failures: &mut Vec<String>,
) {
    let sources: Vec<PathBuf> = doc
        .get("sources")
        .and_then(Value::as_array)
        .unwrap()
        .iter()
        .map(|v| PathBuf::from(v.as_str().unwrap()))
        .collect();
    let batch = doc.get("batch") == Some(&Value::Bool(true));
    let expect = doc.get("fsdigestExpect");
    let results = doc.get("results").and_then(Value::as_object).unwrap();

    if let Some(message) = expect.and_then(|e| e.get("error")).and_then(Value::as_str) {
        match message {
            "path not found" => {
                if !matches!(
                    build_single(&sources[0], &Options::default()),
                    Err(Error::NotFound(_))
                ) {
                    failures.push(format!("{name}: expected NotFound"));
                }
            }
            "unknown algorithm" => {
                for (algorithm, _) in results {
                    if Algorithm::parse(algorithm).is_ok() {
                        failures.push(format!("{name}: '{algorithm}' should be rejected"));
                    }
                }
            }
            other => failures.push(format!("{name}: unknown expectation '{other}'")),
        }
        return;
    }

    for (algorithm_name, result) in results {
        let label = format!("{name}/{algorithm_name}");
        let algorithm = Algorithm::parse(algorithm_name).unwrap();
        let built = if batch || sources.len() > 1 {
            build_batch(&sources, &Options::default())
        } else {
            build_single(&sources[0], &Options::default())
        };
        let mut tree = match built {
            Ok(tree) => tree,
            Err(error) => {
                failures.push(format!("{label}: build failed: {error}"));
                continue;
            }
        };
        let digest = tree
            .compute(&Options::new(algorithm), &NoProgress, &Cancel::new())
            .unwrap();
        let digest_text = digest.as_ref().map(ToString::to_string);

        if result.get("v1").and_then(Value::as_str) == Some("os-dependent") {
            if let Some(other) = expect
                .and_then(|e| e.get("digestEqualsCase"))
                .and_then(Value::as_str)
                && digest_text != digest_of(other, algorithm_name)
            {
                failures.push(format!("{label}: digest differs from case '{other}'"));
            }
        } else {
            if digest_text != digest_field(result.get("digest")) {
                failures.push(format!(
                    "{label}: digest {digest_text:?} != {:?}",
                    digest_field(result.get("digest"))
                ));
            }
            let expected: Vec<(String, u64, String, Option<String>)> = result
                .get("entries")
                .and_then(Value::as_array)
                .unwrap()
                .iter()
                .map(|e| {
                    (
                        e.get("type").and_then(Value::as_str).unwrap().to_string(),
                        e.get("depth").and_then(Value::as_u64).unwrap(),
                        e.get("path").and_then(Value::as_str).unwrap().to_string(),
                        digest_field(e.get("digest")),
                    )
                })
                .collect();
            let actual: Vec<(String, u64, String, Option<String>)> = tree
                .entries()
                .filter(|n| n.in_legacy_report)
                .map(|n| {
                    let tag = match n.kind {
                        NodeKind::Directory => "D",
                        NodeKind::File => "F",
                        NodeKind::Batch => "B",
                    };
                    (
                        tag.to_string(),
                        u64::from(n.depth),
                        n.path.to_string_lossy().into_owned(),
                        n.digest.as_ref().map(ToString::to_string),
                    )
                })
                .collect();
            if actual != expected {
                failures.push(format!(
                    "{label}: entries differ\n  expected {expected:?}\n  actual   {actual:?}"
                ));
            }
            let csv: String = expected
                .iter()
                .map(|(t, d, p, g)| {
                    format!(
                        "({t});>{}{p};{}\n",
                        " ".repeat(*d as usize),
                        g.as_deref().unwrap_or("undefined")
                    )
                })
                .collect();
            if tree.report_csv_legacy() != csv {
                failures.push(format!("{label}: legacy CSV text differs"));
            }

            let expected_groups: Vec<(String, Vec<String>)> = match result.get("duplicates") {
                Some(Value::Array(groups)) => groups
                    .iter()
                    .filter_map(|g| {
                        let digest = digest_field(g.get("digest"))?;
                        let paths = g
                            .get("paths")
                            .and_then(Value::as_array)
                            .unwrap()
                            .iter()
                            .map(|p| p.as_str().unwrap().to_string())
                            .collect();
                        Some((digest, paths))
                    })
                    .collect(),
                _ => Vec::new(),
            };
            let actual_groups: Vec<(String, Vec<String>)> = tree
                .duplicates()
                .into_iter()
                .map(|g| (g.digest.to_string(), g.paths))
                .collect();
            if actual_groups != expected_groups {
                failures.push(format!(
                    "{label}: duplicates differ\n  expected {expected_groups:?}\n  actual   {actual_groups:?}"
                ));
            }
        }

        if let Some(statuses) = expect
            .and_then(|e| e.get("statuses"))
            .and_then(Value::as_object)
        {
            for (path, wanted) in statuses {
                let wanted = wanted.as_str().unwrap();
                match tree
                    .entries()
                    .find(|n| n.path.to_string_lossy() == path.as_str())
                {
                    Some(node) if status_matches(wanted, &node.status) => {}
                    Some(node) => failures.push(format!(
                        "{label}: {path} is {}, expected {wanted}",
                        describe(&node.status)
                    )),
                    None => failures.push(format!("{label}: no node at {path}")),
                }
            }
        }
    }
}

/// Every golden case agrees with the engine for every algorithm.
///
/// Cases that need symlinks or an unreadable file are skipped where the
/// machine cannot make them. The test changes the working directory because
/// the goldens hold paths relative to the scratch folder, so this file keeps
/// all such work in this one test. Do not add a test to this file that uses
/// relative paths; it would race with the directory change.
#[test]
fn goldens_match_the_engine() {
    let work = tempfile::tempdir().unwrap();
    copy_tree(&fixtures().join("trees"), work.path());
    let manifest_text = fs::read_to_string(fixtures().join("test-trees.manifest")).unwrap();
    manifest::build(&manifest::parse(&manifest_text).unwrap(), work.path()).unwrap();

    let mut docs: Vec<(String, Value)> = Vec::new();
    for entry in fs::read_dir(fixtures().join("golden")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "json") {
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            docs.push((
                name,
                json::parse(&fs::read_to_string(&path).unwrap()).unwrap(),
            ));
        }
    }
    docs.sort_by(|a, b| a.0.cmp(&b.0));
    assert!(docs.len() >= 30, "found only {} golden files", docs.len());

    let can_read_secret = fs::File::open(work.path().join("unreadable/secret.txt")).is_ok();
    let digest_of = |case: &str, algorithm: &str| -> Option<String> {
        docs.iter()
            .find(|(n, _)| n == case)
            .and_then(|(_, d)| d.get("results")?.get(algorithm)?.get("digest"))
            .and_then(Value::as_str)
            .map(str::to_string)
    };

    std::env::set_current_dir(work.path()).unwrap();
    let mut failures = Vec::new();
    let mut ran = 0;
    let mut skipped = 0;
    for (name, doc) in &docs {
        match doc.get("requires").and_then(Value::as_str) {
            Some("symlinks") if !cfg!(unix) => {
                skipped += 1;
                continue;
            }
            Some("unreadable") if !cfg!(unix) || can_read_secret => {
                skipped += 1;
                continue;
            }
            _ => {}
        }
        run_case(name, doc, &digest_of, &mut failures);
        ran += 1;
    }
    assert!(ran >= 20, "only {ran} cases ran");
    if cfg!(unix) && !can_read_secret {
        assert_eq!(
            skipped, 0,
            "cases were skipped on a machine that can run them all"
        );
    }
    assert!(
        failures.is_empty(),
        "{} disagreement(s):\n{}",
        failures.len(),
        failures.join("\n")
    );
}
