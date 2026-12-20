// SPDX-License-Identifier: MIT OR Apache-2.0

//! Building a tree from the file system.
//!
//! The walk follows symlinks as grumptech-fs-hasher v1 does and adds two
//! safeguards v1 lacks: a folder that resolves to one of its own ancestors is
//! not entered, and links that never resolve are reported, not lost.
//! Everything v1 would skip stays in the tree with a status, flagged so the
//! legacy report leaves it out.

use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::path::{Component, Path, PathBuf};

use crate::error::Error;
use crate::node::{CycleKind, Node, NodeKind, NodeStatus, reason};
use crate::tree::Tree;

/// What a path turned out to be.
enum Probe {
    /// A readable file, with its size in bytes.
    File(u64),
    /// A folder (whether it can be listed is found out when it is entered).
    Dir,
    /// Something v1 skips: the kind to record and why.
    Excluded(NodeKind, NodeStatus),
}

/// Builds a tree rooted at one file or folder.
///
/// # Arguments
/// * `path` (`impl AsRef<Path>`): the root, as a `&str`, `&Path`, `PathBuf` or
///   anything else that views as a path. A symlink is followed, and the path
///   is kept exactly as given in reports.
///
/// # Returns
/// `Result<Tree, Error>`: the tree, with no digests computed yet.
///
/// # Errors
/// `Error::NotFound` if `path` does not exist; `Error::NotReadable` if it
/// exists but is not a readable file or folder.
pub fn build_single(path: impl AsRef<Path>) -> Result<Tree, Error> {
    let root = root_node(path.as_ref(), 0)?;
    Ok(Tree::new(root))
}

/// Builds a tree whose root is a batch of paths hashed together.
///
/// Empty paths are ignored, as in v1. The batch lists its folders first and
/// then its files, each group in the order given, and the same path may
/// appear more than once.
///
/// # Arguments
/// * `paths` (`&[PathBuf]`): the elements, each a file or folder.
///
/// # Returns
/// `Result<Tree, Error>`: the tree, with no digests computed yet.
///
/// # Errors
/// `Error::NoSources` if no non-empty path is given; otherwise the first
/// failing element's `NotFound` or `NotReadable` error.
pub fn build_batch(paths: &[PathBuf]) -> Result<Tree, Error> {
    let elements: Vec<&PathBuf> = paths.iter().filter(|p| !p.as_os_str().is_empty()).collect();
    if elements.is_empty() {
        return Err(Error::NoSources);
    }
    let joined = elements
        .iter()
        .map(|p| p.to_string_lossy())
        .collect::<Vec<_>>()
        .join(",");
    let mut root = Node::new(NodeKind::Batch, PathBuf::from(joined), 0);
    for path in elements {
        root.children.push(root_node(path, 1)?);
    }
    root.children
        .sort_by_key(|node| node.kind != NodeKind::Directory);
    Ok(Tree::new(root))
}

/// Builds one root, failing if it cannot be used.
///
/// # Arguments
/// * `path` (`&Path`): the root path.
/// * `depth` (`u32`): the depth to give it.
///
/// # Returns
/// `Result<Node, Error>`: the node and everything below it.
///
/// # Errors
/// `Error::NotFound` if the path does not exist; `Error::NotReadable` if v1
/// would have skipped it.
fn root_node(path: &Path, depth: u32) -> Result<Node, Error> {
    if let Err(error) = fs::symlink_metadata(path) {
        return Err(if error.kind() == ErrorKind::NotFound {
            Error::NotFound(path.to_path_buf())
        } else {
            Error::NotReadable {
                path: path.to_path_buf(),
                reason: reason(&error),
            }
        });
    }
    let node = node_for(path.to_path_buf(), depth, &mut Vec::new());
    if node.in_legacy_report {
        return Ok(node);
    }
    Err(Error::NotReadable {
        path: path.to_path_buf(),
        reason: node.status.reason().unwrap_or_default(),
    })
}

/// Decides what a path is, the way v1 does: follow links, and skip anything
/// that cannot be read. A file counts as readable if it can be opened, which
/// can differ from v1's permission check for files the operating system
/// protects in other ways (such as a file another program has locked).
///
/// # Arguments
/// * `path` (`&Path`): the path to inspect.
///
/// # Returns
/// `Probe`: a readable file, a folder, or the reason it is excluded.
fn probe(path: &Path) -> Probe {
    match fs::metadata(path) {
        Err(error) if is_link_loop(&error) => {
            Probe::Excluded(NodeKind::File, NodeStatus::Cycle(CycleKind::LinkChain))
        }
        Err(error) => {
            let is_link = fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink());
            let text = if is_link {
                "broken link".to_string()
            } else {
                reason(&error)
            };
            Probe::Excluded(NodeKind::File, NodeStatus::Unreadable(text))
        }
        Ok(metadata) if metadata.is_file() => match File::open(path) {
            Ok(_) => Probe::File(metadata.len()),
            Err(error) => Probe::Excluded(NodeKind::File, NodeStatus::Unreadable(reason(&error))),
        },
        Ok(metadata) if metadata.is_dir() => Probe::Dir,
        Ok(_) => Probe::Excluded(NodeKind::File, NodeStatus::Skipped),
    }
}

/// The operating system's error number for "too many levels of symbolic links".
#[cfg(any(target_os = "linux", target_os = "android"))]
const LINK_LOOP_CODE: Option<i32> = Some(40);
/// The operating system's error number for "too many levels of symbolic links".
#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd",
    target_os = "dragonfly"
))]
const LINK_LOOP_CODE: Option<i32> = Some(62);
/// The operating system's error for a link that cannot be resolved
/// (`ERROR_CANT_RESOLVE_FILENAME`).
#[cfg(windows)]
const LINK_LOOP_CODE: Option<i32> = Some(1921);
/// Platforms without a known link-loop code report loops as ordinary errors.
#[cfg(not(any(
    target_os = "linux",
    target_os = "android",
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd",
    target_os = "dragonfly",
    windows
)))]
const LINK_LOOP_CODE: Option<i32> = None;

/// Tells whether an error means links that never resolve.
///
/// The standard library has no stable error kind for this, so the platform's
/// raw error number is compared instead.
///
/// # Arguments
/// * `error` (`&io::Error`): the error from looking up a path.
///
/// # Returns
/// `bool`: true if the error is the operating system's link-loop error.
fn is_link_loop(error: &io::Error) -> bool {
    LINK_LOOP_CODE.is_some() && error.raw_os_error() == LINK_LOOP_CODE
}

/// Builds the node for a path and, for a folder, everything below it.
///
/// # Arguments
/// * `path` (`PathBuf`): the report path of the node.
/// * `depth` (`u32`): the node's depth.
/// * `ancestors` (`&mut Vec<PathBuf>`): the real paths of the folders being
///   walked above this one. It is borrowed mutably so the walk can push on
///   the way down and pop on the way back up without copying the list.
///
/// # Returns
/// `Node`: the node; problems are recorded on it, never returned as errors.
fn node_for(path: PathBuf, depth: u32, ancestors: &mut Vec<PathBuf>) -> Node {
    match probe(&path) {
        Probe::File(size) => {
            let mut node = Node::new(NodeKind::File, path, depth);
            node.size = size;
            node
        }
        Probe::Dir => visit_dir(path, depth, ancestors),
        Probe::Excluded(kind, status) => excluded(kind, path, depth, status),
    }
}

/// Builds a folder node by reading and visiting its children.
///
/// # Arguments
/// * `path` (`PathBuf`): the folder's report path.
/// * `depth` (`u32`): the folder's depth.
/// * `ancestors` (`&mut Vec<PathBuf>`): real paths of the folders above.
///
/// # Returns
/// `Node`: the folder, or an excluded node if it is an ancestor loop or
/// cannot be listed.
fn visit_dir(path: PathBuf, depth: u32, ancestors: &mut Vec<PathBuf>) -> Node {
    let real = match fs::canonicalize(&path) {
        Ok(real) => real,
        Err(error) => {
            let status = NodeStatus::Unreadable(reason(&error));
            return excluded(NodeKind::Directory, path, depth, status);
        }
    };
    if ancestors.contains(&real) {
        let status = NodeStatus::Cycle(CycleKind::Ancestor);
        return excluded(NodeKind::Directory, path, depth, status);
    }
    let names = match list_names(&path) {
        Ok(names) => names,
        Err(error) => {
            let status = NodeStatus::Unreadable(reason(&error));
            return excluded(NodeKind::Directory, path, depth, status);
        }
    };
    ancestors.push(real);
    let mut children: Vec<Node> = names
        .iter()
        .map(|name| node_for(join_display(&path, name), depth + 1, ancestors))
        .collect();
    ancestors.pop();
    children.sort_by(|a, b| {
        (a.kind != NodeKind::Directory)
            .cmp(&(b.kind != NodeKind::Directory))
            .then_with(|| name_bytes(&a.path).cmp(name_bytes(&b.path)))
    });
    let mut node = Node::new(NodeKind::Directory, path, depth);
    node.children = children;
    node
}

/// Lists the names inside a folder.
///
/// # Arguments
/// * `path` (`&Path`): the folder.
///
/// # Returns
/// `io::Result<Vec<OsString>>`: the entry names, in no particular order.
///
/// # Errors
/// Any error from opening the folder or from reading any of its entries.
fn list_names(path: &Path) -> io::Result<Vec<OsString>> {
    fs::read_dir(path)?
        .map(|entry| entry.map(|entry| entry.file_name()))
        .collect()
}

/// Creates a node that v1 would skip: kept for reporting, left out of digests
/// and of the legacy report.
///
/// # Arguments
/// * `kind` (`NodeKind`): the kind to record.
/// * `path` (`PathBuf`): the report path.
/// * `depth` (`u32`): the depth.
/// * `status` (`NodeStatus`): why it was excluded.
///
/// # Returns
/// `Node`: with no digest, no children and `in_legacy_report` false.
fn excluded(kind: NodeKind, path: PathBuf, depth: u32, status: NodeStatus) -> Node {
    let mut node = Node::new(kind, path, depth);
    node.status = status;
    node.in_legacy_report = false;
    node
}

/// Returns the bytes of a path's last component, the sort key for siblings.
///
/// The bytes are borrowed from the path, so sorting allocates nothing. On Unix
/// they are the file name's own bytes, which for valid UTF-8 names is exactly
/// UTF-8 byte order; on Windows they are the name's WTF-8 encoding, which
/// orders names the same way.
///
/// # Arguments
/// * `path` (`&Path`): a path with a final component.
///
/// # Returns
/// `&[u8]`: the name's bytes, living as long as `path`.
fn name_bytes(path: &Path) -> &[u8] {
    path.file_name().unwrap_or_default().as_encoded_bytes()
}

/// Joins a name onto a parent path and normalizes the result.
///
/// This is Node's `path.join` as v1 uses it for child paths: a leading `./`
/// disappears, repeated and trailing separators collapse, and `..` removes
/// the component before it.
///
/// # Arguments
/// * `parent` (`&Path`): the folder's report path.
/// * `name` (`&OsStr`): the entry name inside it.
///
/// # Returns
/// `PathBuf`: the normalized path, or `.` if nothing is left.
pub(crate) fn join_display(parent: &Path, name: &OsStr) -> PathBuf {
    let mut parts: Vec<Component<'_>> = Vec::new();
    for component in parent.components().chain(Path::new(name).components()) {
        match component {
            Component::CurDir => {}
            Component::ParentDir => match parts.last() {
                Some(Component::Normal(_)) => {
                    parts.pop();
                }
                Some(Component::RootDir | Component::Prefix(_)) => {}
                _ => parts.push(component),
            },
            other => parts.push(other),
        }
    }
    if parts.is_empty() {
        PathBuf::from(".")
    } else {
        parts.iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::progress::{Cancel, NoProgress};
    use crate::tree::Options;
    use std::fs;

    /// Joins and returns the display text.
    ///
    /// # Arguments
    /// * `parent` (`&str`): the parent path.
    /// * `name` (`&str`): the entry name.
    ///
    /// # Returns
    /// `String`: the normalized joined path.
    fn joined(parent: &str, name: &str) -> String {
        join_display(Path::new(parent), OsStr::new(name))
            .to_string_lossy()
            .into_owned()
    }

    /// Writes files into a temporary folder.
    ///
    /// # Arguments
    /// * `root` (`&Path`): the folder to create files in.
    /// * `files` (`&[(&str, &str)]`): relative path and content pairs; parent
    ///   folders are created.
    ///
    /// # Returns
    /// `()`: the files exist on return.
    fn write_files(root: &Path, files: &[(&str, &str)]) {
        for (name, content) in files {
            let path = root.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
    }

    /// Lists the report paths of a tree's nodes relative to its root.
    ///
    /// # Arguments
    /// * `tree` (`&Tree`): the tree.
    ///
    /// # Returns
    /// `Vec<String>`: pre-order paths with the root prefix removed.
    fn relative_paths(tree: &Tree) -> Vec<String> {
        let root = tree.root().path.clone();
        tree.entries()
            .skip(1)
            .map(|n| {
                n.path
                    .strip_prefix(&root)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect()
    }

    /// Joining matches Node's path.join on the cases that matter to reports.
    #[test]
    fn join_matches_node_path_join() {
        assert_eq!(joined("sample/folder-c", "x"), "sample/folder-c/x");
        assert_eq!(joined("./sample/folder-c", "x"), "sample/folder-c/x");
        assert_eq!(joined("sample/folder-c/", "x"), "sample/folder-c/x");
        assert_eq!(joined("a//b", "x"), "a/b/x");
        assert_eq!(joined("a/../b", "x"), "b/x");
        assert_eq!(joined("a/..", "x"), "x");
        assert_eq!(joined("..", "x"), "../x");
        assert_eq!(joined("../..", "x"), "../../x");
        assert_eq!(joined(".", "x"), "x");
        assert_eq!(joined("/", "x"), "/x");
        assert_eq!(joined("/a/b", "x y"), "/a/b/x y");
    }

    /// Folders come first, then files, each by UTF-8 bytes (capitals before
    /// lowercase, accented letters after ASCII).
    #[test]
    fn children_are_sorted_dirs_first_then_by_bytes() {
        let dir = tempfile::tempdir().unwrap();
        write_files(
            dir.path(),
            &[
                ("b.txt", "b"),
                ("a.txt", "a"),
                ("Z.txt", "z"),
                ("é.txt", "e"),
                ("sub1/x", "x"),
                ("Sub2/x", "x"),
            ],
        );
        let tree = build_single(dir.path()).unwrap();
        let names: Vec<_> = tree
            .root()
            .children
            .iter()
            .map(|n| name_bytes(&n.path).to_vec())
            .collect();
        let text: Vec<_> = names
            .iter()
            .map(|b| String::from_utf8_lossy(b).into_owned())
            .collect();
        assert_eq!(text, ["Sub2", "sub1", "Z.txt", "a.txt", "b.txt", "é.txt"]);
    }

    /// Empty folders and dot files are kept, and digests exist only where content does.
    #[test]
    fn empty_folders_and_hidden_files() {
        let dir = tempfile::tempdir().unwrap();
        write_files(dir.path(), &[(".hidden", "h"), ("empty/.keep", "")]);
        fs::create_dir(dir.path().join("nothing")).unwrap();
        let mut tree = build_single(dir.path()).unwrap();
        assert_eq!(
            relative_paths(&tree),
            ["empty", "empty/.keep", "nothing", ".hidden"]
        );
        assert!(
            tree.compute(&Options::default(), &NoProgress, &Cancel::new())
                .unwrap()
                .is_some()
        );
        let nothing = tree
            .root()
            .children
            .iter()
            .find(|n| n.path.ends_with("nothing"))
            .unwrap();
        assert_eq!(nothing.digest, None);
        assert!(nothing.in_legacy_report);
    }

    /// A missing root is `NotFound`, and a root given as an empty string too.
    #[test]
    fn missing_root_is_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let error = build_single(dir.path().join("nope")).unwrap_err();
        assert!(matches!(error, Error::NotFound(_)));
        assert!(matches!(
            build_single(Path::new("")),
            Err(Error::NotFound(_))
        ));
    }

    /// A batch joins its element paths, lists folders first, keeps the given
    /// order within each group, and allows repeats.
    #[test]
    fn batch_orders_folders_first_and_keeps_repeats() {
        let dir = tempfile::tempdir().unwrap();
        write_files(dir.path(), &[("z.txt", "z"), ("a.txt", "a"), ("d/x", "x")]);
        let paths: Vec<PathBuf> = ["z.txt", "d", "a.txt", "z.txt"]
            .iter()
            .map(|name| dir.path().join(name))
            .collect();
        let tree = build_batch(&paths).unwrap();
        let root = tree.root();
        assert_eq!(root.kind, NodeKind::Batch);
        assert_eq!(root.depth, 0);
        assert!(root.path.to_string_lossy().matches(',').count() == 3);
        let order: Vec<_> = root.children.iter().map(|n| (n.kind, n.depth)).collect();
        assert_eq!(
            order,
            [
                (NodeKind::Directory, 1),
                (NodeKind::File, 1),
                (NodeKind::File, 1),
                (NodeKind::File, 1)
            ]
        );
        let files: Vec<_> = root.children[1..].iter().map(|n| n.path.clone()).collect();
        assert_eq!(
            files,
            [paths[0].clone(), paths[2].clone(), paths[3].clone()]
        );
    }

    /// Empty paths are ignored, and a batch of only empty paths is an error.
    #[test]
    fn batch_ignores_empty_paths() {
        assert!(matches!(build_batch(&[]), Err(Error::NoSources)));
        assert!(matches!(
            build_batch(&[PathBuf::new()]),
            Err(Error::NoSources)
        ));
        let dir = tempfile::tempdir().unwrap();
        write_files(dir.path(), &[("f", "f")]);
        let tree = build_batch(&[PathBuf::new(), dir.path().join("f")]).unwrap();
        assert_eq!(tree.root().children.len(), 1);
    }

    /// A missing element stops the batch with `NotFound`.
    #[test]
    fn batch_with_missing_element_fails() {
        let dir = tempfile::tempdir().unwrap();
        let result = build_batch(&[dir.path().join("missing")]);
        assert!(matches!(result, Err(Error::NotFound(_))));
    }

    #[cfg(unix)]
    mod symlinks {
        use super::*;
        use std::os::unix::fs::{PermissionsExt, symlink};

        /// A dangling link is kept, reported as a broken link, and left out of
        /// the legacy report and digest.
        #[test]
        fn dangling_link_is_reported_not_hashed() {
            let dir = tempfile::tempdir().unwrap();
            write_files(dir.path(), &[("ok.txt", "ok")]);
            symlink("missing.txt", dir.path().join("old")).unwrap();
            let mut tree = build_single(dir.path()).unwrap();
            tree.compute(&Options::default(), &NoProgress, &Cancel::new())
                .unwrap();
            let old = tree
                .root()
                .children
                .iter()
                .find(|n| n.path.ends_with("old"))
                .unwrap();
            assert_eq!(
                old.status,
                NodeStatus::Unreadable("broken link".to_string())
            );
            assert!(!old.in_legacy_report);
            let ok = tree
                .root()
                .children
                .iter()
                .find(|n| n.path.ends_with("ok.txt"))
                .unwrap();
            assert_eq!(tree.root().digest, ok.digest);
            assert_eq!(tree.report_csv_legacy().lines().count(), 2);
        }

        /// Links to each other never resolve; both are reported as a link chain.
        #[test]
        fn link_chain_is_a_cycle() {
            let dir = tempfile::tempdir().unwrap();
            symlink("y", dir.path().join("x")).unwrap();
            symlink("x", dir.path().join("y")).unwrap();
            write_files(dir.path(), &[("ok.txt", "ok")]);
            let tree = build_single(dir.path()).unwrap();
            let statuses: Vec<_> = tree
                .root()
                .children
                .iter()
                .map(|n| n.status.clone())
                .collect();
            assert_eq!(
                statuses,
                [
                    NodeStatus::Ok,
                    NodeStatus::Cycle(CycleKind::LinkChain),
                    NodeStatus::Cycle(CycleKind::LinkChain)
                ]
            );
        }

        /// A link up to an ancestor is not entered, so the tree is finite and
        /// its digest equals the tree without the link.
        #[test]
        fn ancestor_link_is_cut() {
            let dir = tempfile::tempdir().unwrap();
            write_files(dir.path(), &[("a/f.txt", "f")]);
            fs::create_dir(dir.path().join("a/b")).unwrap();
            symlink("../..", dir.path().join("a/b/up")).unwrap();
            let mut with_link = build_single(dir.path()).unwrap();
            let up = with_link
                .entries()
                .find(|n| n.path.ends_with("up"))
                .unwrap();
            assert_eq!(up.status, NodeStatus::Cycle(CycleKind::Ancestor));
            assert!(up.children.is_empty());
            fs::remove_file(dir.path().join("a/b/up")).unwrap();
            let mut without = build_single(dir.path()).unwrap();
            let options = Options::default();
            assert_eq!(
                with_link
                    .compute(&options, &NoProgress, &Cancel::new())
                    .unwrap(),
                without
                    .compute(&options, &NoProgress, &Cancel::new())
                    .unwrap()
            );
        }

        /// Two links to one folder are two copies, not a loop.
        #[test]
        fn same_target_twice_counts_twice() {
            let dir = tempfile::tempdir().unwrap();
            write_files(dir.path(), &[("shared/s.txt", "s")]);
            symlink("shared", dir.path().join("l1")).unwrap();
            symlink("shared", dir.path().join("l2")).unwrap();
            let tree = build_single(dir.path()).unwrap();
            assert_eq!(
                tree.entries().filter(|n| n.path.ends_with("s.txt")).count(),
                3
            );
            assert!(tree.entries().all(|n| n.status == NodeStatus::Ok));
        }

        /// A link given as the root is followed and keeps the caller's path.
        #[test]
        fn root_link_is_followed() {
            let dir = tempfile::tempdir().unwrap();
            write_files(dir.path(), &[("real/f.txt", "f")]);
            symlink("real", dir.path().join("link")).unwrap();
            let root = dir.path().join("link");
            let tree = build_single(&root).unwrap();
            assert_eq!(tree.root().path, root);
            assert_eq!(tree.root().children.len(), 1);
        }

        /// A pipe is skipped silently, as v1 does: it has a `Skipped` status,
        /// no line in the legacy report, and does not count as unreadable. As a
        /// root it is an error. Skipped where `mkfifo` is unavailable.
        #[test]
        fn pipe_is_skipped() {
            let dir = tempfile::tempdir().unwrap();
            write_files(dir.path(), &[("ok.txt", "ok")]);
            let pipe = dir.path().join("pipe");
            let made = std::process::Command::new("mkfifo").arg(&pipe).status();
            if !made.is_ok_and(|status| status.success()) {
                return;
            }
            let mut tree = build_single(dir.path()).unwrap();
            tree.compute(&Options::default(), &NoProgress, &Cancel::new())
                .unwrap();
            let node = tree
                .root()
                .children
                .iter()
                .find(|n| n.path.ends_with("pipe"))
                .unwrap();
            assert_eq!(node.status, NodeStatus::Skipped);
            assert!(!node.in_legacy_report);
            assert_eq!(tree.totals().unreadable, 0);
            assert_eq!(tree.report_csv_legacy().lines().count(), 2);
            assert!(matches!(
                build_single(&pipe),
                Err(Error::NotReadable { .. })
            ));
        }

        /// A batch element that is a link is followed and keeps the given path.
        #[test]
        fn batch_element_may_be_a_link() {
            let dir = tempfile::tempdir().unwrap();
            write_files(dir.path(), &[("real/f.txt", "f")]);
            let link = dir.path().join("link");
            symlink("real", &link).unwrap();
            let tree = build_batch(std::slice::from_ref(&link)).unwrap();
            let element = &tree.root().children[0];
            assert_eq!(
                (element.kind, element.depth, &element.path),
                (NodeKind::Directory, 1, &link)
            );
            assert_eq!(element.children.len(), 1);
        }

        /// An unreadable file is excluded with a reason; the rest is hashed.
        /// Skipped when the tests run as a user who can read anything.
        #[test]
        fn unreadable_file_is_excluded() {
            let dir = tempfile::tempdir().unwrap();
            write_files(dir.path(), &[("ok.txt", "ok"), ("secret.txt", "s")]);
            let secret = dir.path().join("secret.txt");
            fs::set_permissions(&secret, fs::Permissions::from_mode(0o000)).unwrap();
            if File::open(&secret).is_ok() {
                return;
            }
            let tree = build_single(dir.path()).unwrap();
            let node = tree
                .root()
                .children
                .iter()
                .find(|n| n.path.ends_with("secret.txt"))
                .unwrap();
            assert_eq!(
                node.status,
                NodeStatus::Unreadable("permission denied".to_string())
            );
            assert!(!node.in_legacy_report);
            assert_eq!(tree.totals().unreadable, 1);
        }
    }
}
