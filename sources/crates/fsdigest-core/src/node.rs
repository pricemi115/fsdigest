// SPDX-License-Identifier: MIT OR Apache-2.0

//! The nodes of a digest tree.

use std::io;
use std::path::PathBuf;

use crate::digest::Digest;

/// What a node is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    /// A regular file, or a link that resolves to one. Links that never
    /// resolve, dangling links and special files such as pipes are recorded
    /// as files too, with a status that says they were not read.
    File,
    /// A folder, or a link that resolves to one.
    Directory,
    /// The root of a list of paths hashed together.
    Batch,
}

/// Why a link was not followed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CycleKind {
    /// A folder that resolves to one of its own ancestors.
    Ancestor,
    /// Links that point at each other and never resolve to anything.
    LinkChain,
}

/// How reading a node went.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum NodeStatus {
    /// Read normally.
    Ok,
    /// Could not be read; the text says why, such as `permission denied` or
    /// `broken link`.
    Unreadable(String),
    /// Not followed, to avoid looping.
    Cycle(CycleKind),
    /// Not a regular file or folder (a pipe, socket or device), so there is
    /// nothing to hash; v1 skips these silently and so does the digest.
    Skipped,
}

impl NodeStatus {
    /// Returns the status as one lowercase word.
    ///
    /// # Returns
    /// `&'static str`: `ok`, `unreadable`, `cycle` or `skipped`.
    pub fn name(&self) -> &'static str {
        match self {
            NodeStatus::Ok => "ok",
            NodeStatus::Unreadable(_) => "unreadable",
            NodeStatus::Cycle(_) => "cycle",
            NodeStatus::Skipped => "skipped",
        }
    }

    /// Explains a status that is not `Ok`.
    ///
    /// # Returns
    /// `Option<String>`: the reason (an I/O reason such as `permission denied`,
    /// `ancestor`, `link chain` or `not a file or folder`), or `None` for `Ok`.
    pub fn reason(&self) -> Option<String> {
        match self {
            NodeStatus::Ok => None,
            NodeStatus::Unreadable(reason) => Some(reason.clone()),
            NodeStatus::Cycle(CycleKind::Ancestor) => Some("ancestor".to_string()),
            NodeStatus::Cycle(CycleKind::LinkChain) => Some("link chain".to_string()),
            NodeStatus::Skipped => Some("not a file or folder".to_string()),
        }
    }
}

/// One file, folder or batch in a tree.
///
/// A node owns its children outright, so the tree needs no reference counting
/// and no parent pointers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    /// What the node is.
    pub kind: NodeKind,
    /// The path as it appears in reports: the root exactly as the caller gave
    /// it, every deeper path joined and normalized like Node's `path.join`.
    /// For a batch it is the element paths joined with `,`.
    pub path: PathBuf,
    /// Nesting depth; the root is 0 and a batch's elements are 1.
    pub depth: u32,
    /// File size in bytes; 0 for folders and batches.
    pub size: u64,
    /// The digest, or `None` where the legacy rule has none: empty folders,
    /// folders holding only digest-less children, and unreadable nodes.
    pub digest: Option<Digest>,
    /// How reading the node went.
    pub status: NodeStatus,
    /// Whether grumptech-fs-hasher v1 would list this node. False for nodes it
    /// skips silently (unreadable, broken links, link loops); those stay in
    /// the tree so they can be reported, but never enter the legacy report.
    pub in_legacy_report: bool,
    /// Subfolders first, then files, each sorted by the UTF-8 bytes of the name.
    pub children: Vec<Node>,
}

impl Node {
    /// Creates a node with no digest and no children.
    ///
    /// # Arguments
    /// * `kind` (`NodeKind`): what the node is.
    /// * `path` (`PathBuf`): the report path.
    /// * `depth` (`u32`): nesting depth.
    ///
    /// # Returns
    /// `Node`: status `Ok`, size 0, listed in the legacy report.
    pub(crate) fn new(kind: NodeKind, path: PathBuf, depth: u32) -> Node {
        Node {
            kind,
            path,
            depth,
            size: 0,
            digest: None,
            status: NodeStatus::Ok,
            in_legacy_report: true,
            children: Vec::new(),
        }
    }

    /// Returns the path as text, with `/` as the separator on every platform.
    ///
    /// Reports use `/` everywhere, so output is the same on Windows. A path
    /// that is not valid Unicode is converted lossily.
    ///
    /// # Returns
    /// `String`: the path text.
    pub fn display_path(&self) -> String {
        let text = self.path.to_string_lossy().into_owned();
        if cfg!(windows) {
            text.replace('\\', "/")
        } else {
            text
        }
    }

    /// Returns this node's line in v1's CSV report, without the newline.
    ///
    /// The line is `(D|F|B);>`, one space per level of depth, the path, `;`,
    /// and the digest (or the word `undefined`).
    ///
    /// # Returns
    /// `Option<String>`: the line, or `None` if v1 would not list this node.
    pub fn legacy_csv_line(&self) -> Option<String> {
        if !self.in_legacy_report {
            return None;
        }
        let tag = match self.kind {
            NodeKind::Directory => 'D',
            NodeKind::File => 'F',
            NodeKind::Batch => 'B',
        };
        let digest = self.digest.as_ref().map_or("undefined", Digest::as_str);
        Some(format!(
            "({tag});>{}{};{digest}",
            " ".repeat(self.depth as usize),
            self.display_path()
        ))
    }
}

/// Describes an I/O error in a few lowercase words.
///
/// # Arguments
/// * `error` (`&io::Error`): the error.
///
/// # Returns
/// `String`: the error kind's description, such as `permission denied`.
pub(crate) fn reason(error: &io::Error) -> String {
    error.kind().to_string()
}

/// An iterator over a tree in pre-order: a node, then its children in order.
///
/// It holds a stack of nodes still to visit. The `'a` in `Entries<'a>` says
/// the iterator borrows the tree, so the tree cannot change or go away while
/// the iterator exists.
#[derive(Clone, Debug)]
pub struct Entries<'a> {
    stack: Vec<&'a Node>,
}

impl<'a> Entries<'a> {
    /// Starts an iteration at a node.
    ///
    /// # Arguments
    /// * `root` (`&'a Node`): the first node to yield.
    ///
    /// # Returns
    /// `Entries<'a>`: an iterator over `root` and everything below it.
    pub(crate) fn new(root: &'a Node) -> Entries<'a> {
        Entries { stack: vec![root] }
    }
}

impl<'a> Iterator for Entries<'a> {
    type Item = &'a Node;

    /// Yields the next node in pre-order.
    ///
    /// # Returns
    /// `Option<&'a Node>`: the next node, or `None` when the tree is done.
    fn next(&mut self) -> Option<&'a Node> {
        let node = self.stack.pop()?;
        self.stack.extend(node.children.iter().rev());
        Some(node)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a leaf with a path, depth and optional digest text.
    ///
    /// # Arguments
    /// * `kind` (`NodeKind`): the kind.
    /// * `path` (`&str`): the path.
    /// * `depth` (`u32`): the depth.
    /// * `digest` (`Option<&str>`): digest text, if any.
    ///
    /// # Returns
    /// `Node`: the node.
    fn leaf(kind: NodeKind, path: &str, depth: u32, digest: Option<&str>) -> Node {
        let mut node = Node::new(kind, PathBuf::from(path), depth);
        node.digest = digest.map(|text| Digest::from_bytes(text.as_bytes()));
        node
    }

    /// Lines indent by depth, tag by kind, and print `undefined` without a digest.
    #[test]
    fn csv_line_format() {
        let mut node = leaf(NodeKind::File, "r/a b.txt", 2, None);
        assert_eq!(
            node.legacy_csv_line().unwrap(),
            "(F);>  r/a b.txt;undefined"
        );
        node.digest = Some(Digest::from_bytes(&[0xAB]));
        assert_eq!(node.legacy_csv_line().unwrap(), "(F);>  r/a b.txt;AB");
        assert!(
            leaf(NodeKind::Directory, "d", 0, None)
                .legacy_csv_line()
                .unwrap()
                .starts_with("(D);>d;")
        );
        assert!(
            leaf(NodeKind::Batch, "a,b", 0, None)
                .legacy_csv_line()
                .unwrap()
                .starts_with("(B);>a,b;")
        );
    }

    /// Nodes v1 would skip have no line.
    #[test]
    fn excluded_nodes_have_no_csv_line() {
        let mut node = leaf(NodeKind::File, "x", 1, None);
        node.in_legacy_report = false;
        assert_eq!(node.legacy_csv_line(), None);
    }

    /// Iteration is pre-order, children left to right.
    #[test]
    fn entries_are_pre_order() {
        let mut root = leaf(NodeKind::Directory, "r", 0, None);
        let mut a = leaf(NodeKind::Directory, "r/a", 1, None);
        a.children.push(leaf(NodeKind::File, "r/a/x", 2, None));
        a.children.push(leaf(NodeKind::File, "r/a/y", 2, None));
        root.children.push(a);
        root.children.push(leaf(NodeKind::File, "r/z", 1, None));
        let order: Vec<_> = Entries::new(&root)
            .map(|node| node.path.to_str().unwrap())
            .collect();
        assert_eq!(order, ["r", "r/a", "r/a/x", "r/a/y", "r/z"]);
    }

    /// Statuses map to the documented words and reasons.
    #[test]
    fn status_words_and_reasons() {
        assert_eq!(
            (NodeStatus::Ok.name(), NodeStatus::Ok.reason()),
            ("ok", None)
        );
        let chain = NodeStatus::Cycle(CycleKind::LinkChain);
        assert_eq!(
            (chain.name(), chain.reason()),
            ("cycle", Some("link chain".to_string()))
        );
        let ancestor = NodeStatus::Cycle(CycleKind::Ancestor);
        assert_eq!(ancestor.reason(), Some("ancestor".to_string()));
        let locked = NodeStatus::Unreadable("permission denied".into());
        assert_eq!(
            (locked.name(), locked.reason()),
            ("unreadable", Some("permission denied".to_string()))
        );
        let skipped = NodeStatus::Skipped;
        assert_eq!(
            (skipped.name(), skipped.reason()),
            ("skipped", Some("not a file or folder".to_string()))
        );
    }

    /// Reasons are the lowercase error-kind text.
    #[test]
    fn reason_text() {
        let error = io::Error::from(io::ErrorKind::PermissionDenied);
        assert_eq!(reason(&error), "permission denied");
    }
}
