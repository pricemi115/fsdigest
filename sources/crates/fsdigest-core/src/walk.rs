// SPDX-License-Identifier: MIT OR Apache-2.0

//! Building a tree from the file system.
//!
//! The walk follows symlinks as grumptech-fs-hasher v1 does and adds two
//! safeguards v1 lacks: a folder that resolves to one of its own ancestors is
//! not entered, and links that never resolve are reported, not lost.
//! Everything v1 would skip stays in the tree with a status, flagged so the
//! legacy report leaves it out.

use std::ffi::{OsStr, OsString};
use std::fs::{self, File, Metadata};
use std::io::{self, ErrorKind};
use std::path::{Component, Path, PathBuf};

use crate::error::Error;
use crate::node::{CycleKind, Node, NodeKind, NodeStatus, reason};
use crate::tree::{Options, Tree};

/// What makes a folder the same folder however it was reached.
#[derive(Debug, PartialEq, Eq)]
enum DirId {
    /// The device and inode numbers, which the system answers from the folder
    /// itself. Cheap whatever the depth, and it also sees through bind mounts.
    /// Only Unix has such numbers.
    #[cfg(unix)]
    Inode(u64, u64),
    /// The folder's real path, for systems or file systems with no usable inode.
    Path(PathBuf),
}

/// Works out a folder's identity.
///
/// # Arguments
/// * `path` (`&Path`): the folder's path.
/// * `metadata` (`&Metadata`): what the system said about it, already in hand.
///
/// # Returns
/// `io::Result<DirId>`: the inode identity on Unix when the inode is usable,
/// otherwise the canonical path.
///
/// # Errors
/// Any error from resolving the real path.
fn dir_id(path: &Path, metadata: &Metadata) -> io::Result<DirId> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if metadata.ino() != 0 {
            return Ok(DirId::Inode(metadata.dev(), metadata.ino()));
        }
    }
    let _ = metadata;
    fs::canonicalize(path).map(DirId::Path)
}

/// State carried through one build: the folders being walked and the node budget.
struct Walk {
    /// The identities of the folders above the one being visited. The walk
    /// pushes on the way down and pops on the way back up, so the list is never
    /// copied.
    ancestors: Vec<DirId>,
    /// How many nodes have been created so far.
    created: u64,
    /// The most nodes allowed, or `None` for no limit.
    limit: Option<u64>,
}

impl Walk {
    /// Starts a walk with nothing created.
    ///
    /// # Arguments
    /// * `options` (`&Options`): where the node limit comes from.
    ///
    /// # Returns
    /// `Walk`: an empty walk.
    fn new(options: &Options) -> Walk {
        Walk {
            ancestors: Vec::new(),
            created: 0,
            limit: options.max_nodes,
        }
    }

    /// Counts one more node.
    ///
    /// # Returns
    /// `bool`: `true` while the walk is within its limit. Once it is over, every
    /// further call returns `false`, and the walk stops doing real work.
    fn admit(&mut self) -> bool {
        self.created = self.created.saturating_add(1);
        !self.over()
    }

    /// Tells whether the limit has been passed.
    ///
    /// # Returns
    /// `bool`: `true` if more nodes were created than the limit allows.
    fn over(&self) -> bool {
        self.limit.is_some_and(|limit| self.created > limit)
    }

    /// Tells how many more names are worth reading from a folder.
    ///
    /// # Returns
    /// `usize`: one more than the nodes left in the budget (enough to notice
    /// the limit being passed), or no cap when there is no limit.
    fn room(&self) -> usize {
        match self.limit {
            Some(limit) => usize::try_from(limit.saturating_sub(self.created).saturating_add(1))
                .unwrap_or(usize::MAX),
            None => usize::MAX,
        }
    }

    /// Turns an over-limit walk into its error.
    ///
    /// # Returns
    /// `Result<(), Error>`: `Err(Error::TooLarge)` if the limit was passed.
    fn check(&self) -> Result<(), Error> {
        match self.limit {
            Some(limit) if self.over() => Err(Error::TooLarge { limit }),
            _ => Ok(()),
        }
    }
}

/// What a path turned out to be.
enum Probe {
    /// A readable file, with its size in bytes.
    File(u64),
    /// A folder, with its metadata (whether it can be listed is found out when
    /// it is entered).
    Dir(Metadata),
    /// Something v1 skips: the kind to record and why.
    Excluded(NodeKind, NodeStatus),
}

/// Builds a tree rooted at one file or folder.
///
/// # Arguments
/// * `path` (`impl AsRef<Path>`): the root, as a `&str`, `&Path`, `PathBuf` or
///   anything else that views as a path. A symlink is followed, and the path
///   is kept exactly as given in reports.
/// * `options` (`&Options`): the build's node limit (`max_nodes`).
///
/// # Returns
/// `Result<Tree, Error>`: the tree, with no digests computed yet.
///
/// # Errors
/// `Error::NotFound` if `path` does not exist; `Error::NotReadable` if it
/// exists but is not a readable file or folder; `Error::TooLarge` if the tree
/// has more nodes than `options.max_nodes`.
pub fn build_single(path: impl AsRef<Path>, options: &Options) -> Result<Tree, Error> {
    let mut walk = Walk::new(options);
    let root = root_node(path.as_ref(), 0, &mut walk)?;
    walk.check()?;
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
/// * `options` (`&Options`): the build's node limit (`max_nodes`), shared by
///   all the elements together.
///
/// # Returns
/// `Result<Tree, Error>`: the tree, with no digests computed yet.
///
/// # Errors
/// `Error::NoSources` if no non-empty path is given. If one element cannot be
/// used, its `NotFound` or `NotReadable` error; if several cannot,
/// `Error::Roots` with one cause for each, and nothing is hashed. A folder
/// that opens but fails partway through the build is found later, and only
/// the first such failure is reported. `Error::TooLarge` if the elements
/// together have more nodes than `options.max_nodes`.
pub fn build_batch(paths: &[PathBuf], options: &Options) -> Result<Tree, Error> {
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
    let mut unusable: Vec<Error> = elements
        .iter()
        .filter_map(|path| check_root(path).err())
        .collect();
    match unusable.len() {
        0 => {}
        1 => return Err(unusable.remove(0)),
        _ => return Err(Error::Roots(unusable)),
    }
    let mut walk = Walk::new(options);
    for path in elements {
        root.children.push(root_node(path, 1, &mut walk)?);
    }
    walk.check()?;
    root.children
        .sort_by_key(|node| node.kind != NodeKind::Directory);
    Ok(Tree::new(root))
}

/// Checks that a root path can at least be looked up.
///
/// # Arguments
/// * `path` (`&Path`): the root path.
///
/// # Returns
/// `Result<(), Error>`: `Ok` if the path exists, as a link or otherwise.
///
/// # Errors
/// `Error::NotFound` if it does not exist; `Error::NotReadable` for any other
/// failure to look it up.
fn check_exists(path: &Path) -> Result<(), Error> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => {
            Err(Error::NotFound(path.to_path_buf()))
        }
        Err(error) => Err(Error::NotReadable {
            path: path.to_path_buf(),
            reason: reason(&error),
        }),
    }
}

/// Checks that a root can be used, without building anything below it.
///
/// A file must open, a link must lead somewhere, and a folder must be
/// listable, the same tests `root_node` applies while it builds.
///
/// # Arguments
/// * `path` (`&Path`): the root path.
///
/// # Returns
/// `Result<(), Error>`: `Ok` if the root can be used.
///
/// # Errors
/// `Error::NotFound` if it does not exist; `Error::NotReadable` if it exists
/// but v1 would have skipped it.
fn check_root(path: &Path) -> Result<(), Error> {
    check_exists(path)?;
    let unusable = |reason: String| Error::NotReadable {
        path: path.to_path_buf(),
        reason,
    };
    match probe(path) {
        Probe::File(_) => Ok(()),
        Probe::Dir(_) => fs::read_dir(path)
            .map(|_| ())
            .map_err(|error| unusable(reason(&error))),
        Probe::Excluded(_, status) => Err(unusable(status.reason().unwrap_or_default())),
    }
}

/// Builds one root, failing if it cannot be used.
///
/// # Arguments
/// * `path` (`&Path`): the root path.
/// * `depth` (`u32`): the depth to give it.
/// * `walk` (`&mut Walk`): the walk's shared state.
///
/// # Returns
/// `Result<Node, Error>`: the node and everything below it.
///
/// # Errors
/// `Error::NotFound` if the path does not exist; `Error::NotReadable` if v1
/// would have skipped it.
fn root_node(path: &Path, depth: u32, walk: &mut Walk) -> Result<Node, Error> {
    check_exists(path)?;
    let node = node_for(path.to_path_buf(), depth, walk);
    if node.in_legacy_report || walk.over() {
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
        Ok(metadata) if metadata.is_dir() => Probe::Dir(metadata),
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
/// * `walk` (`&mut Walk`): the folders being walked above this one and the
///   node budget. It is borrowed mutably so the walk can push and pop
///   ancestors, and count nodes, without copying anything.
///
/// # Returns
/// `Node`: the node; problems are recorded on it, never returned as errors.
/// Once the node limit is passed this returns a placeholder at once, and the
/// caller reports `Error::TooLarge`.
fn node_for(path: PathBuf, depth: u32, walk: &mut Walk) -> Node {
    if !walk.admit() {
        return excluded(NodeKind::File, path, depth, NodeStatus::Skipped);
    }
    match probe(&path) {
        Probe::File(size) => {
            let mut node = Node::new(NodeKind::File, path, depth);
            node.size = size;
            node
        }
        Probe::Dir(metadata) => visit_dir(path, depth, &metadata, walk),
        Probe::Excluded(kind, status) => excluded(kind, path, depth, status),
    }
}

/// Builds a folder node by reading and visiting its children.
///
/// # Arguments
/// * `path` (`PathBuf`): the folder's report path.
/// * `depth` (`u32`): the folder's depth.
/// * `metadata` (`&Metadata`): what `probe` learned about the folder.
/// * `walk` (`&mut Walk`): the walk's shared state.
///
/// # Returns
/// `Node`: the folder, or an excluded node if it is an ancestor loop or
/// cannot be listed.
fn visit_dir(path: PathBuf, depth: u32, metadata: &Metadata, walk: &mut Walk) -> Node {
    let real = match dir_id(&path, metadata) {
        Ok(real) => real,
        Err(error) => {
            let status = NodeStatus::Unreadable(reason(&error));
            return excluded(NodeKind::Directory, path, depth, status);
        }
    };
    if walk.ancestors.contains(&real) {
        let status = NodeStatus::Cycle(CycleKind::Ancestor);
        return excluded(NodeKind::Directory, path, depth, status);
    }
    let names = match list_names(&path, walk.room()) {
        Ok(names) => names,
        Err(error) => {
            let status = NodeStatus::Unreadable(reason(&error));
            return excluded(NodeKind::Directory, path, depth, status);
        }
    };
    walk.ancestors.push(real);
    let mut children: Vec<Node> = Vec::with_capacity(names.len());
    for name in &names {
        if walk.over() {
            break;
        }
        children.push(node_for(join_display(&path, name), depth + 1, walk));
    }
    walk.ancestors.pop();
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
/// * `room` (`usize`): the most names to read; the rest are left unread.
///
/// # Returns
/// `io::Result<Vec<OsString>>`: up to `room` entry names, in no particular
/// order.
///
/// # Errors
/// Any error from opening the folder or from reading any of its entries.
fn list_names(path: &Path, room: usize) -> io::Result<Vec<OsString>> {
    fs::read_dir(path)?
        .take(room)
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
    /// `String`: the normalized joined path, written with `/` even on Windows.
    fn joined(parent: &str, name: &str) -> String {
        join_display(Path::new(parent), OsStr::new(name))
            .to_string_lossy()
            .replace('\\', "/")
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
    /// `Vec<String>`: pre-order paths with the root prefix removed, written
    /// with `/` even on Windows.
    fn relative_paths(tree: &Tree) -> Vec<String> {
        let root = tree.root().path.clone();
        tree.entries()
            .skip(1)
            .map(|n| {
                n.path
                    .strip_prefix(&root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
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
        let tree = build_single(dir.path(), &Options::default()).unwrap();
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
        let mut tree = build_single(dir.path(), &Options::default()).unwrap();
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
        let error = build_single(dir.path().join("nope"), &Options::default()).unwrap_err();
        assert!(matches!(error, Error::NotFound(_)));
        assert!(matches!(
            build_single(Path::new(""), &Options::default()),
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
        let tree = build_batch(&paths, &Options::default()).unwrap();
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
        assert!(matches!(
            build_batch(&[], &Options::default()),
            Err(Error::NoSources)
        ));
        assert!(matches!(
            build_batch(&[PathBuf::new()], &Options::default()),
            Err(Error::NoSources)
        ));
        let dir = tempfile::tempdir().unwrap();
        write_files(dir.path(), &[("f", "f")]);
        let tree =
            build_batch(&[PathBuf::new(), dir.path().join("f")], &Options::default()).unwrap();
        assert_eq!(tree.root().children.len(), 1);
    }

    /// Every unusable root is reported at once, in the order given, and the
    /// usable roots are not built.
    #[test]
    fn batch_reports_every_unusable_root() {
        let dir = tempfile::tempdir().unwrap();
        let good = dir.path().join("good");
        fs::create_dir(&good).unwrap();
        let first = dir.path().join("gone-1");
        let second = dir.path().join("gone-2");
        let error = build_batch(
            &[good.clone(), first.clone(), good, second.clone()],
            &Options::default(),
        )
        .unwrap_err();
        assert_eq!(
            error,
            Error::Roots(vec![Error::NotFound(first), Error::NotFound(second)])
        );
    }

    /// A single bad root among several is returned as itself, not wrapped.
    #[test]
    fn batch_with_one_bad_root_reports_just_that_one() {
        let dir = tempfile::tempdir().unwrap();
        let gone = dir.path().join("gone");
        let error = build_batch(
            &[dir.path().to_path_buf(), gone.clone()],
            &Options::default(),
        )
        .unwrap_err();
        assert_eq!(error, Error::NotFound(gone));
    }

    /// A dangling link counts as an unusable root, with the same cause it has
    /// on its own, and sits beside a missing one.
    #[cfg(unix)]
    #[test]
    fn batch_reports_a_dangling_link_with_a_missing_root() {
        let dir = tempfile::tempdir().unwrap();
        let dangling = dir.path().join("dangling");
        std::os::unix::fs::symlink(dir.path().join("nowhere"), &dangling).unwrap();
        let gone = dir.path().join("gone");
        let error =
            build_batch(&[gone.clone(), dangling.clone()], &Options::default()).unwrap_err();
        assert_eq!(
            error,
            Error::Roots(vec![
                Error::NotFound(gone),
                Error::NotReadable {
                    path: dangling,
                    reason: "broken link".to_string(),
                },
            ])
        );
    }

    /// A folder that cannot be listed is caught with the other bad roots.
    #[cfg(unix)]
    #[test]
    fn batch_reports_an_unlistable_folder() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let locked = dir.path().join("locked");
        fs::create_dir(&locked).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        if fs::read_dir(&locked).is_ok() {
            fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
            return;
        }
        let gone = dir.path().join("gone");
        let result = build_batch(&[locked.clone(), gone.clone()], &Options::default());
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            result.unwrap_err(),
            Error::Roots(vec![
                Error::NotReadable {
                    path: locked,
                    reason: "permission denied".to_string(),
                },
                Error::NotFound(gone),
            ])
        );
    }

    /// A missing element stops the batch with `NotFound`.
    #[test]
    fn batch_with_missing_element_fails() {
        let dir = tempfile::tempdir().unwrap();
        let result = build_batch(&[dir.path().join("missing")], &Options::default());
        assert!(matches!(result, Err(Error::NotFound(_))));
    }

    /// Builds with a node limit.
    ///
    /// # Arguments
    /// * `limit` (`Option<u64>`): the limit.
    ///
    /// # Returns
    /// `Options`: default options with `max_nodes` set.
    fn limited(limit: Option<u64>) -> Options {
        Options {
            max_nodes: limit,
            ..Options::default()
        }
    }

    /// A tree exactly at the limit builds; one node more fails with the limit
    /// named, and no limit builds anything.
    #[test]
    fn node_limit_is_inclusive() {
        let dir = tempfile::tempdir().unwrap();
        write_files(dir.path(), &[("a/x", "x"), ("a/y", "y"), ("b", "b")]);
        assert!(build_single(dir.path(), &limited(Some(5))).is_ok());
        assert_eq!(
            build_single(dir.path(), &limited(Some(4))).err(),
            Some(Error::TooLarge { limit: 4 })
        );
        assert!(build_single(dir.path(), &limited(None)).is_ok());
    }

    /// A flat folder of N files passes with a limit of N + 1 (the folder and
    /// its files) and fails with one less, whether or not the listing is cut
    /// short.
    #[test]
    fn flat_folder_hits_the_limit_exactly() {
        let dir = tempfile::tempdir().unwrap();
        let files: Vec<(String, &str)> = (0..7).map(|i| (format!("f{i}"), "x")).collect();
        let files: Vec<(&str, &str)> = files.iter().map(|(n, c)| (n.as_str(), *c)).collect();
        write_files(dir.path(), &files);
        assert!(build_single(dir.path(), &limited(Some(8))).is_ok());
        assert_eq!(
            build_single(dir.path(), &limited(Some(7))).err(),
            Some(Error::TooLarge { limit: 7 })
        );
        assert_eq!(
            build_single(dir.path(), &limited(Some(1))).err(),
            Some(Error::TooLarge { limit: 1 })
        );
    }

    /// A mistyped element is reported as missing even when an earlier element
    /// is big enough to pass the limit, and before any walking starts.
    #[test]
    fn batch_reports_missing_roots_before_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        write_files(dir.path(), &[("one/a", "a"), ("one/b", "b")]);
        let paths = [dir.path().join("one"), dir.path().join("typo")];
        assert!(matches!(
            build_batch(&paths, &limited(Some(1))),
            Err(Error::NotFound(_))
        ));
    }

    /// The elements of a batch share one budget, and the limit counts the
    /// elements themselves.
    #[test]
    fn batch_shares_the_node_limit() {
        let dir = tempfile::tempdir().unwrap();
        write_files(dir.path(), &[("one/a", "a"), ("two/b", "b")]);
        let paths = [dir.path().join("one"), dir.path().join("two")];
        assert!(build_batch(&paths, &limited(Some(4))).is_ok());
        assert_eq!(
            build_batch(&paths, &limited(Some(3))).err(),
            Some(Error::TooLarge { limit: 3 })
        );
    }

    #[cfg(unix)]
    mod symlinks {
        use super::*;
        use std::os::unix::fs::{PermissionsExt, symlink};

        /// A small tree of links that expands a few real folders into millions
        /// of entries stops at the limit instead of exhausting memory.
        #[test]
        fn link_expansion_stops_at_the_limit() {
            let dir = tempfile::tempdir().unwrap();
            let (fan, levels) = (10, 9);
            for level in 0..=levels {
                fs::create_dir(dir.path().join(format!("d{level}"))).unwrap();
            }
            fs::write(dir.path().join(format!("d{levels}/leaf")), "x").unwrap();
            for level in 0..levels {
                for i in 0..fan {
                    let target = format!("../d{}", level + 1);
                    symlink(target, dir.path().join(format!("d{level}/l{i}"))).unwrap();
                }
            }
            let started = std::time::Instant::now();
            let result = build_single(dir.path().join("d0"), &limited(Some(20_000)));
            assert_eq!(result.err(), Some(Error::TooLarge { limit: 20_000 }));
            assert!(
                started.elapsed().as_secs() < 20,
                "took {:?}",
                started.elapsed()
            );
        }

        /// A dangling link is kept, reported as a broken link, and left out of
        /// the legacy report and digest.
        #[test]
        fn dangling_link_is_reported_not_hashed() {
            let dir = tempfile::tempdir().unwrap();
            write_files(dir.path(), &[("ok.txt", "ok")]);
            symlink("missing.txt", dir.path().join("old")).unwrap();
            let mut tree = build_single(dir.path(), &Options::default()).unwrap();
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
            let tree = build_single(dir.path(), &Options::default()).unwrap();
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
            let mut with_link = build_single(dir.path(), &Options::default()).unwrap();
            let up = with_link
                .entries()
                .find(|n| n.path.ends_with("up"))
                .unwrap();
            assert_eq!(up.status, NodeStatus::Cycle(CycleKind::Ancestor));
            assert!(up.children.is_empty());
            fs::remove_file(dir.path().join("a/b/up")).unwrap();
            let mut without = build_single(dir.path(), &Options::default()).unwrap();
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
            let tree = build_single(dir.path(), &Options::default()).unwrap();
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
            let tree = build_single(&root, &Options::default()).unwrap();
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
            let mut tree = build_single(dir.path(), &Options::default()).unwrap();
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
                build_single(&pipe, &Options::default()),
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
            let tree = build_batch(std::slice::from_ref(&link), &Options::default()).unwrap();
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
            let tree = build_single(dir.path(), &Options::default()).unwrap();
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
