// SPDX-License-Identifier: MIT OR Apache-2.0

//! Writers for each output format.

use std::io::{self, Write};

use fsdigest_core::{Algorithm, Node, NodeKind, Tree};

use crate::json::Object;

/// The JSON-lines schema version, raised only when a field is renamed or removed.
pub const SCHEMA: u64 = 1;

/// Writes the CSV report in v1's format.
///
/// # Arguments
/// * `out` (`&mut impl Write`): the destination.
/// * `tree` (`&Tree`): a computed tree.
///
/// # Returns
/// `io::Result<()>`: `Ok` when everything was written.
///
/// # Errors
/// Any error from the destination.
pub fn write_csv_legacy(out: &mut impl Write, tree: &Tree) -> io::Result<()> {
    out.write_all(tree.report_csv_legacy().as_bytes())
}

/// Writes an indented listing: the digest, then the tree of names.
///
/// Folders end in `/`. A node that was not read normally is followed by its
/// status in brackets. Nodes without a digest show `-`. Under a batch, each
/// element shows its full path, since the final names alone can repeat.
///
/// # Arguments
/// * `out` (`&mut impl Write`): the destination.
/// * `tree` (`&Tree`): a computed tree.
///
/// # Returns
/// `io::Result<()>`: `Ok` when everything was written.
///
/// # Errors
/// Any error from the destination.
pub fn write_tree(out: &mut impl Write, tree: &Tree) -> io::Result<()> {
    let width = tree
        .entries()
        .filter_map(|n| n.digest.as_ref().map(|d| d.as_str().len()))
        .max()
        .unwrap_or(1);
    for node in tree.entries() {
        let digest = node.digest.as_ref().map_or("-", |d| d.as_str());
        let full_path = node.depth == 0 || (node.depth == 1 && tree.root().kind == NodeKind::Batch);
        let label = if full_path {
            node.display_path()
        } else {
            node.path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        };
        let slash = if node.kind == NodeKind::Directory {
            "/"
        } else {
            ""
        };
        let note = match node.status.reason() {
            None => String::new(),
            Some(reason) => format!(" [{}: {reason}]", node.status.name()),
        };
        writeln!(
            out,
            "{digest:<width$}  {}{label}{slash}{note}",
            "  ".repeat(node.depth as usize)
        )?;
    }
    Ok(())
}

/// Builds the JSON line for one node.
///
/// # Arguments
/// * `node` (`&Node`): the node.
///
/// # Returns
/// `String`: the `entry` record, without a newline.
fn entry_line(node: &Node) -> String {
    let kind = match node.kind {
        NodeKind::File => "file",
        NodeKind::Directory => "dir",
        NodeKind::Batch => "batch",
    };
    let reason = node.status.reason();
    let csv = node.legacy_csv_line();
    let mut object = Object::new();
    object
        .string("type", "entry")
        .string("kind", kind)
        .string("path", &node.display_path())
        .number("depth", u64::from(node.depth))
        .number("size", node.size)
        .opt_string("digest", node.digest.as_ref().map(|d| d.as_str()))
        .string("status", node.status.name())
        .opt_string("reason", reason.as_deref())
        .opt_string("legacy_csv", csv.as_deref());
    object.finish()
}

/// Writes the JSON-lines report: a header, one entry per node in pre-order,
/// and a summary.
///
/// # Arguments
/// * `out` (`&mut impl Write`): the destination.
/// * `tree` (`&Tree`): a computed tree.
/// * `algorithm` (`Algorithm`): the algorithm used, for the header.
/// * `elapsed_ms` (`u64`): milliseconds spent, for the summary.
///
/// # Returns
/// `io::Result<()>`: `Ok` when everything was written.
///
/// # Errors
/// Any error from the destination.
pub fn write_jsonl(
    out: &mut impl Write,
    tree: &Tree,
    algorithm: Algorithm,
    elapsed_ms: u64,
) -> io::Result<()> {
    let mut header = Object::new();
    header
        .string("type", "header")
        .number("schema", SCHEMA)
        .string("version", fsdigest_core::VERSION)
        .string("algorithm", algorithm.name())
        .string("mode", "legacy");
    writeln!(out, "{}", header.finish())?;
    for node in tree.entries() {
        writeln!(out, "{}", entry_line(node))?;
    }
    let totals = tree.totals();
    let mut summary = Object::new();
    summary
        .string("type", "summary")
        .opt_string(
            "root_digest",
            tree.root().digest.as_ref().map(|d| d.as_str()),
        )
        .number("files", totals.files)
        .number("dirs", totals.dirs)
        .number("bytes", totals.bytes)
        .number("unreadable", totals.unreadable)
        .number("elapsed_ms", elapsed_ms);
    writeln!(out, "{}", summary.finish())
}

/// Builds the JSON error record written to standard error.
///
/// # Arguments
/// * `code` (`&str`): `not_found`, `usage` or `io`.
/// * `message` (`&str`): a description for people.
/// * `path` (`Option<&str>`): the path concerned, if any.
///
/// # Returns
/// `String`: the `error` record, without a newline.
pub fn error_line(code: &str, message: &str, path: Option<&str>) -> String {
    let mut object = Object::new();
    object
        .string("type", "error")
        .string("code", code)
        .string("message", message)
        .opt_string("path", path);
    object.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use fsdigest_core::{Options, build_single};
    use std::fs;

    /// Builds and computes a small tree: `d/` holding `a.txt` and `b.txt`,
    /// plus an empty folder `e/`.
    ///
    /// # Returns
    /// `(tempfile::TempDir, Tree)`: the folder (kept alive by the caller) and the tree.
    fn sample() -> (tempfile::TempDir, Tree) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("d");
        fs::create_dir_all(root.join("e")).unwrap();
        fs::write(root.join("a.txt"), "alpha").unwrap();
        fs::write(root.join("b.txt"), "bravo").unwrap();
        let mut tree = build_single(&root).unwrap();
        tree.compute(&Options::default());
        (dir, tree)
    }

    /// The listing aligns digests, indents by depth and marks folders.
    #[test]
    fn tree_listing() {
        let (_dir, tree) = sample();
        let mut out = Vec::new();
        write_tree(&mut out, &tree).unwrap();
        let text = String::from_utf8(out).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 4);
        assert!(lines[0].ends_with("/d/") || lines[0].ends_with("d/"));
        assert!(lines[1].starts_with("-    ") && lines[1].ends_with("  e/"));
        assert!(lines[2].ends_with("    a.txt"));
        assert!(lines[2].len() > 64);
    }

    /// JSON lines have a header, one entry per node, and a summary, each valid
    /// on its own line, with the legacy CSV line embedded.
    #[test]
    fn jsonl_records() {
        let (_dir, tree) = sample();
        let mut out = Vec::new();
        write_jsonl(&mut out, &tree, Algorithm::Sha256, 7).unwrap();
        let text = String::from_utf8(out).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 6);
        assert_eq!(
            lines[0],
            format!(
                r#"{{"type":"header","schema":1,"version":"{}","algorithm":"sha256","mode":"legacy"}}"#,
                fsdigest_core::VERSION
            )
        );
        assert!(lines[1].starts_with(r#"{"type":"entry","kind":"dir","path":""#));
        assert!(lines[2].contains(r#""kind":"dir""#) && lines[2].contains(r#""digest":null"#));
        assert!(lines[3].contains(r#""kind":"file""#) && lines[3].contains(r#""size":5"#));
        assert!(lines[3].contains(r#""status":"ok","reason":null,"legacy_csv":"(F);>"#));
        assert!(lines[5].starts_with(r#"{"type":"summary","root_digest":""#));
        assert!(
            lines[5].ends_with(r#""files":2,"dirs":2,"bytes":10,"unreadable":0,"elapsed_ms":7}"#)
        );
    }

    /// The legacy report passes through unchanged.
    #[test]
    fn csv_passthrough() {
        let (_dir, tree) = sample();
        let mut out = Vec::new();
        write_csv_legacy(&mut out, &tree).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), tree.report_csv_legacy());
    }

    /// Error records escape their text and use null for no path.
    #[test]
    fn error_records() {
        assert_eq!(
            error_line("usage", "bad \"x\"", None),
            r#"{"type":"error","code":"usage","message":"bad \"x\"","path":null}"#
        );
        assert!(error_line("not_found", "m", Some("a/b")).ends_with(r#""path":"a/b"}"#));
    }
}
