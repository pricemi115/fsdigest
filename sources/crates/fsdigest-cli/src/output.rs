// SPDX-License-Identifier: MIT OR Apache-2.0

//! Writers for each output format.

use std::io::{self, Write};

use fsdigest_core::{Algorithm, DuplicateGroup, Node, NodeKind, ProgressUpdate, Tree};

use crate::json::Object;

/// The JSON-lines schema version, raised only when a field is renamed or removed.
pub const SCHEMA: u64 = 1;

/// Makes text safe to show on a terminal.
///
/// File names can hold anything, including the escape sequences that move the
/// cursor, change colors, set the window title or forge extra lines. Control
/// characters (C0, DEL and C1), line and paragraph separators and the
/// characters that reorder text direction are replaced with a visible
/// `\u{..}` form, and a backslash is doubled so the escapes stay
/// unambiguous; every other character is kept.
///
/// # Arguments
/// * `text` (`&str`): a name, path or message that came from outside.
///
/// # Returns
/// `String`: the text with those characters escaped.
pub fn visible(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c == '\\' {
            out.push_str("\\\\");
        } else if crate::json::is_hostile(c) {
            out.push_str(&format!("\\u{{{:x}}}", c as u32));
        } else {
            out.push(c);
        }
    }
    out
}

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
/// element shows its full path, since the final names alone can repeat. Names
/// are passed through `visible`, so a hostile file name cannot send commands to
/// the terminal or fake extra lines.
///
/// # Arguments
/// * `out` (`&mut impl Write`): the destination.
/// * `tree` (`&Tree`): a computed tree.
/// * `duplicates` (`Option<&[DuplicateGroup]>`): when `Some`, a section after
///   the listing naming each group, or saying there are none.
///
/// # Returns
/// `io::Result<()>`: `Ok` when everything was written.
///
/// # Errors
/// Any error from the destination.
pub fn write_tree(
    out: &mut impl Write,
    tree: &Tree,
    duplicates: Option<&[DuplicateGroup]>,
) -> io::Result<()> {
    let width = tree
        .entries()
        .filter_map(|n| n.digest.as_ref().map(|d| d.as_str().len()))
        .max()
        .unwrap_or(1);
    for node in tree.entries() {
        let digest = node.digest.as_ref().map_or("-", |d| d.as_str());
        let full_path = node.depth == 0 || (node.depth == 1 && tree.root().kind == NodeKind::Batch);
        let label = visible(&if full_path {
            node.display_path()
        } else {
            node.path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        });
        let slash = if node.kind == NodeKind::Directory {
            "/"
        } else {
            ""
        };
        let note = match node.status.reason() {
            None => String::new(),
            Some(reason) => format!(" [{}: {}]", node.status.name(), visible(&reason)),
        };
        writeln!(
            out,
            "{digest:<width$}  {}{label}{slash}{note}",
            "  ".repeat(node.depth as usize)
        )?;
    }
    match duplicates {
        None => {}
        Some([]) => writeln!(out, "\nDuplicates: none")?,
        Some(groups) => {
            writeln!(out, "\nDuplicates:")?;
            for group in groups {
                let note = if group.passthrough {
                    "  (a folder repeating its only child)"
                } else {
                    ""
                };
                writeln!(out, "{}{note}", group.digest)?;
                for path in &group.paths {
                    writeln!(out, "  {}", visible(path))?;
                }
            }
        }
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
/// * `duplicates` (`Option<&[DuplicateGroup]>`): the groups to write as
///   `duplicate` records after the entries, or `None` to write none.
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
    duplicates: Option<&[DuplicateGroup]>,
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
    for group in duplicates.unwrap_or_default() {
        let mut object = Object::new();
        object
            .string("type", "duplicate")
            .string("digest", group.digest.as_str())
            .strings("paths", &group.paths)
            .boolean("passthrough", group.passthrough);
        writeln!(out, "{}", object.finish())?;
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

/// Builds the JSON progress record written to standard error.
///
/// # Arguments
/// * `update` (`ProgressUpdate`): the counts to report.
///
/// # Returns
/// `String`: the `progress` record, without a newline.
pub fn progress_line(update: ProgressUpdate) -> String {
    let mut object = Object::new();
    object
        .string("type", "progress")
        .number("files_done", update.files_done)
        .number("files_total", update.files_total)
        .number("bytes_done", update.bytes_done)
        .number("bytes_total", update.bytes_total);
    object.finish()
}

/// Builds the JSON error record written to standard error.
///
/// # Arguments
/// * `code` (`&str`): `not_found`, `usage`, `io`, `too_large` or `cancelled`.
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
    use fsdigest_core::{Cancel, NoProgress, Options, build_single};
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
        let mut tree = build_single(&root, &Options::default()).unwrap();
        tree.compute(&Options::default(), &NoProgress, &Cancel::new())
            .unwrap();
        (dir, tree)
    }

    /// Controls, separators and direction overrides become visible escapes;
    /// ordinary text, including non-ASCII, is untouched.
    #[test]
    fn visible_escapes_hostile_characters() {
        assert_eq!(visible("a\u{1b}[31mb"), "a\\u{1b}[31mb");
        assert_eq!(
            visible("x\ny\r\u{7}\u{7f}\u{85}"),
            "x\\u{a}y\\u{d}\\u{7}\\u{7f}\\u{85}"
        );
        assert_eq!(
            visible("a\u{202e}b\u{2066}\u{2028}"),
            "a\\u{202e}b\\u{2066}\\u{2028}"
        );
        assert_eq!(
            visible("héllo 日本語 🙂 with space"),
            "héllo 日本語 🙂 with space"
        );
        assert_eq!(visible(""), "");
        assert_eq!(visible("bs\\u{1b}x"), "bs\\\\u{1b}x");
        assert_eq!(visible("\u{9b}31m"), "\\u{9b}31m");
    }

    /// The listing aligns digests, indents by depth and marks folders.
    #[test]
    fn tree_listing() {
        let (_dir, tree) = sample();
        let mut out = Vec::new();
        write_tree(&mut out, &tree, None).unwrap();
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
        write_jsonl(&mut out, &tree, Algorithm::Sha256, None, 7).unwrap();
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
