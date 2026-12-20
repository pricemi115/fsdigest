// SPDX-License-Identifier: MIT OR Apache-2.0

//! A built digest tree: computing digests and reading the results.

use crate::algorithm::Algorithm;
use crate::digest::{Digest, combine};
use crate::hash::{BUFFER_SIZE, hash_file};
use crate::node::{Entries, Node, NodeKind, NodeStatus, reason};

/// Which digest rules to apply.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Mode {
    /// The rules of grumptech-fs-hasher v1.1.2.
    #[default]
    Legacy,
}

/// Settings for computing digests. Build one with `Options::new` or
/// `Options::default`; more settings will be added over time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Options {
    /// The hash algorithm.
    pub algorithm: Algorithm,
    /// The digest rules.
    pub mode: Mode,
}

/// Counts over a computed tree.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Totals {
    /// Files read and hashed, or at least read without a status problem.
    pub files: u64,
    /// Folders, including those with no digest, those that could not be listed
    /// and links back to an ancestor folder.
    pub dirs: u64,
    /// Total size in bytes of the files counted in `files`.
    pub bytes: u64,
    /// Nodes that could not be read or were not followed (a cycle). Pipes,
    /// sockets and devices (`Skipped`) are not counted.
    pub unreadable: u64,
}

impl Options {
    /// Creates options for an algorithm, with every other setting at its default.
    ///
    /// # Arguments
    /// * `algorithm` (`Algorithm`): the hash algorithm.
    ///
    /// # Returns
    /// `Options`: legacy mode with `algorithm`.
    pub fn new(algorithm: Algorithm) -> Options {
        Options {
            algorithm,
            ..Options::default()
        }
    }
}

/// A tree of nodes, ready to compute digests.
#[derive(Clone, Debug)]
pub struct Tree {
    root: Node,
}

impl Tree {
    /// Wraps a built root node.
    ///
    /// # Arguments
    /// * `root` (`Node`): the root, which the tree takes ownership of.
    ///
    /// # Returns
    /// `Tree`: a tree with no digests computed yet.
    pub(crate) fn new(root: Node) -> Tree {
        Tree { root }
    }

    /// Returns the root node.
    ///
    /// # Returns
    /// `&Node`: the root, borrowed from the tree.
    pub fn root(&self) -> &Node {
        &self.root
    }

    /// Hashes every readable file and combines digests up the tree.
    ///
    /// A file that cannot be read gets a status and no digest; it never stops
    /// the scan. Digests are recomputed on every call, but a node that failed
    /// to read keeps its status, so build a new tree to retry it.
    ///
    /// # Arguments
    /// * `options` (`&Options`): the algorithm and mode.
    ///
    /// # Returns
    /// `Option<Digest>`: the root digest, or `None` when nothing under the
    /// root has one.
    pub fn compute(&mut self, options: &Options) -> Option<Digest> {
        let mut buffer = vec![0u8; BUFFER_SIZE];
        compute_node(&mut self.root, options.algorithm, &mut buffer);
        self.root.digest.clone()
    }

    /// Iterates over every node in pre-order, the root first.
    ///
    /// # Returns
    /// `Entries<'_>`: an iterator that borrows the tree.
    pub fn entries(&self) -> Entries<'_> {
        Entries::new(&self.root)
    }

    /// Counts files, folders, bytes and unreadable nodes.
    ///
    /// # Returns
    /// `Totals`: the counts over the whole tree.
    pub fn totals(&self) -> Totals {
        let mut totals = Totals::default();
        for node in self.entries() {
            match (&node.status, node.kind) {
                (NodeStatus::Skipped, _) => {}
                (NodeStatus::Ok, NodeKind::File) => {
                    totals.files += 1;
                    totals.bytes += node.size;
                }
                (NodeStatus::Ok, NodeKind::Directory) => totals.dirs += 1,
                (NodeStatus::Ok, NodeKind::Batch) => {}
                (_, NodeKind::Directory) => {
                    totals.dirs += 1;
                    totals.unreadable += 1;
                }
                (_, _) => totals.unreadable += 1,
            }
        }
        totals
    }

    /// Writes the tree as grumptech-fs-hasher v1's CSV report.
    ///
    /// Every line ends with a newline. Sibling order is fsdigest's: folders
    /// first, then files, each by name bytes.
    ///
    /// # Returns
    /// `String`: one line per node v1 would list.
    pub fn report_csv_legacy(&self) -> String {
        let mut report = String::new();
        for line in self.entries().filter_map(Node::legacy_csv_line) {
            report.push_str(&line);
            report.push('\n');
        }
        report
    }
}

/// Computes digests for a node and everything below it.
///
/// The buffer is `&mut [u8]`: one exclusive borrow handed down the recursion.
/// Each call reborrows it for the duration of a single child, so only one
/// part of the walk uses it at a time and no copy is made.
///
/// # Arguments
/// * `node` (`&mut Node`): the node to fill in; its children are filled first.
/// * `algorithm` (`Algorithm`): the algorithm to hash with.
/// * `buffer` (`&mut [u8]`): scratch space for file reads.
///
/// # Returns
/// `()`: results are stored on the nodes.
fn compute_node(node: &mut Node, algorithm: Algorithm, buffer: &mut [u8]) {
    match node.kind {
        NodeKind::File => {
            if node.status != NodeStatus::Ok {
                return;
            }
            match hash_file(&node.path, algorithm, buffer) {
                Ok(digest) => node.digest = Some(digest),
                Err(error) => {
                    node.digest = None;
                    node.status = NodeStatus::Unreadable(reason(&error));
                }
            }
        }
        NodeKind::Directory | NodeKind::Batch => {
            for child in node.children.iter_mut() {
                compute_node(child, algorithm, buffer);
            }
            node.digest = combine(algorithm, node.children.iter().map(|c| c.digest.as_ref()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::walk::build_single;
    use std::fs;

    /// Computes the SHA-256 digest of a string, the long way, for expected values.
    ///
    /// # Arguments
    /// * `text` (`&str`): the content.
    ///
    /// # Returns
    /// `Digest`: its SHA-256.
    fn sha256(text: &str) -> Digest {
        let mut hasher = Algorithm::Sha256.hasher();
        hasher.update(text.as_bytes());
        Digest::from_bytes(&hasher.finalize())
    }

    /// A folder digest is the combine of its file digests; the CSV lists the
    /// folder first, then the files by name, one line each.
    #[test]
    fn folder_digest_report_and_totals() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("b.txt"), "bravo").unwrap();
        fs::write(dir.path().join("a.txt"), "alpha").unwrap();
        fs::create_dir(dir.path().join("empty")).unwrap();
        let mut tree = build_single(dir.path()).unwrap();
        let digest = tree.compute(&Options::default());
        let (a, b) = (sha256("alpha"), sha256("bravo"));
        assert_eq!(digest, combine(Algorithm::Sha256, [Some(&a), Some(&b)]));
        let root = dir.path().to_string_lossy();
        let expected = format!(
            "(D);>{root};{}\n(D);> {root}/empty;undefined\n(F);> {root}/a.txt;{a}\n(F);> {root}/b.txt;{b}\n",
            digest.unwrap()
        );
        assert_eq!(tree.report_csv_legacy(), expected);
        let totals = tree.totals();
        assert_eq!(
            (totals.files, totals.dirs, totals.bytes, totals.unreadable),
            (2, 2, 10, 0)
        );
    }

    /// A folder with no digests anywhere has no digest and no digest in its parent.
    #[test]
    fn digest_free_folders_have_none() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("x/y/z")).unwrap();
        let mut tree = build_single(dir.path()).unwrap();
        assert_eq!(tree.compute(&Options::default()), None);
    }

    /// A file that disappears after the build gets a status and no digest, but
    /// stays in the legacy report as `undefined`, as v1 prints it.
    #[test]
    fn file_lost_after_build_is_reported_and_listed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gone.txt");
        fs::write(&path, "x").unwrap();
        let mut tree = build_single(&path).unwrap();
        fs::remove_file(&path).unwrap();
        assert_eq!(tree.compute(&Options::default()), None);
        assert!(matches!(tree.root().status, NodeStatus::Unreadable(_)));
        assert!(tree.report_csv_legacy().ends_with(";undefined\n"));
        assert_eq!(tree.totals().unreadable, 1);
    }

    /// Computing again with another algorithm replaces every digest.
    #[test]
    fn compute_can_be_repeated() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("f"), "data").unwrap();
        let mut tree = build_single(dir.path()).unwrap();
        let first = tree.compute(&Options::default()).unwrap();
        let md5 = tree.compute(&Options::new(Algorithm::Md5)).unwrap();
        assert_eq!(first.as_str().len(), 64);
        assert_eq!(md5.as_str().len(), 32);
    }
}
