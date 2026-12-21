// SPDX-License-Identifier: MIT OR Apache-2.0

//! A built digest tree: computing digests and reading the results.

use std::ops::ControlFlow;
use std::sync::atomic::{AtomicU64, Ordering};

use rayon::iter::{IntoParallelIterator, ParallelIterator};

use crate::algorithm::Algorithm;
use crate::digest::{Digest, combine};
use crate::duplicates::{self, DuplicateGroup};
use crate::error::Error;
use crate::hash::{BUFFER_SIZE, hash_file};
use crate::node::{Entries, Node, NodeKind, NodeStatus, reason};
use crate::progress::{Cancel, Progress, ProgressUpdate};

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
    /// The most files and folders a build may create, or `None` for no limit.
    /// Links to folders are followed and counted each time they are reached,
    /// so the limit is what stops a small tree of links from expanding without
    /// end. A build over the limit fails with `Error::TooLarge`; `Some(0)`
    /// refuses everything, unlike the command line's `0`, which means no limit.
    /// Each node takes about 150 bytes plus the length of its path, so deep
    /// trees with long paths need several gigabytes at five million nodes.
    pub max_nodes: Option<u64>,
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
    /// Files are hashed in parallel on rayon's thread pool, one file per
    /// thread at a time, so open files never outnumber the threads. A file
    /// that cannot be read gets a status and no digest; it never stops the
    /// scan. Digests are recomputed on every call, but a node that failed to
    /// read keeps its status, so build a new tree to retry it.
    ///
    /// # Arguments
    /// * `options` (`&Options`): the algorithm and mode.
    /// * `progress` (`&dyn Progress`): told how far the work has got, from the
    ///   worker threads.
    /// * `cancel` (`&Cancel`): checked before each file and after every read.
    ///
    /// # Returns
    /// `Result<Option<Digest>, Error>`: the root digest, or `None` when nothing
    /// under the root has one.
    ///
    /// # Errors
    /// `Error::Cancelled` if `cancel` was triggered. The tree then holds no
    /// digests at all. A file that failed to read before the cancel keeps its
    /// `Unreadable` status.
    pub fn compute(
        &mut self,
        options: &Options,
        progress: &dyn Progress,
        cancel: &Cancel,
    ) -> Result<Option<Digest>, Error> {
        let algorithm = options.algorithm;
        {
            let mut files: Vec<&mut Node> = Vec::new();
            collect_files(&mut self.root, &mut files);
            let counters = Counters::new(&files);
            files.into_par_iter().for_each_init(
                || vec![0u8; BUFFER_SIZE],
                |buffer, node| hash_node(node, algorithm, buffer, &counters, progress, cancel),
            );
            if !cancel.is_cancelled() {
                progress.update(counters.snapshot());
            }
        }
        if cancel.is_cancelled() {
            clear_digests(&mut self.root);
            return Err(Error::Cancelled);
        }
        combine_node(&mut self.root, algorithm);
        Ok(self.root.digest.clone())
    }

    /// Finds groups of nodes that share a digest.
    ///
    /// Every node with a digest in the legacy report counts, folders and the
    /// batch root included. Groups appear in the order their first member
    /// appears in `entries`. Nodes with no digest are never grouped, and a
    /// tree that has not been computed has no groups.
    ///
    /// # Returns
    /// `Vec<DuplicateGroup>`: each group has two or more members.
    pub fn duplicates(&self) -> Vec<DuplicateGroup> {
        duplicates::find(&self.root)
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
                    totals.bytes = totals.bytes.saturating_add(node.size);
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

/// Running counts shared by every worker thread.
struct Counters {
    files_done: AtomicU64,
    files_total: u64,
    bytes_done: AtomicU64,
    bytes_total: u64,
}

impl Counters {
    /// Starts counting for a set of files.
    ///
    /// # Arguments
    /// * `files` (`&[&mut Node]`): every file that will be read.
    ///
    /// # Returns
    /// `Counters`: zero done, with totals from the files' sizes.
    fn new(files: &[&mut Node]) -> Counters {
        Counters {
            files_done: AtomicU64::new(0),
            files_total: files.len() as u64,
            bytes_done: AtomicU64::new(0),
            bytes_total: files
                .iter()
                .fold(0u64, |total, node| total.saturating_add(node.size)),
        }
    }

    /// Reads the current counts.
    ///
    /// # Returns
    /// `ProgressUpdate`: the counts now.
    fn snapshot(&self) -> ProgressUpdate {
        ProgressUpdate::new(
            self.files_done.load(Ordering::Relaxed),
            self.files_total,
            self.bytes_done.load(Ordering::Relaxed),
            self.bytes_total,
        )
    }
}

/// Gathers a mutable reference to every file that should be read.
///
/// Each folder's `children.iter_mut()` hands out one `&mut Node` per child,
/// and the borrow checker knows no two overlap, so references to all the
/// files in the tree can sit in one `Vec` and be given to different threads.
/// The `'a` ties every reference to the borrow of the tree they came from.
///
/// # Arguments
/// * `node` (`&'a mut Node`): the node to search below.
/// * `files` (`&mut Vec<&'a mut Node>`): where the readable files are added.
///
/// # Returns
/// `()`: results are added to `files`.
fn collect_files<'a>(node: &'a mut Node, files: &mut Vec<&'a mut Node>) {
    match node.kind {
        NodeKind::File => {
            if node.status == NodeStatus::Ok {
                files.push(node);
            }
        }
        NodeKind::Directory | NodeKind::Batch => {
            for child in node.children.iter_mut() {
                collect_files(child, files);
            }
        }
    }
}

/// Hashes one file and stores the result on its node.
///
/// # Arguments
/// * `node` (`&mut Node`): a readable file.
/// * `algorithm` (`Algorithm`): the algorithm to hash with.
/// * `buffer` (`&mut [u8]`): this thread's scratch space for reads.
/// * `counters` (`&Counters`): the shared counts to advance.
/// * `progress` (`&dyn Progress`): told after every read and every file.
/// * `cancel` (`&Cancel`): checked before the file and after every read.
///
/// # Returns
/// `()`: results are stored on the node; a cancelled file keeps no digest.
fn hash_node(
    node: &mut Node,
    algorithm: Algorithm,
    buffer: &mut [u8],
    counters: &Counters,
    progress: &dyn Progress,
    cancel: &Cancel,
) {
    if cancel.is_cancelled() {
        return;
    }
    let outcome = hash_file(&node.path, algorithm, buffer, |count| {
        counters
            .bytes_done
            .fetch_add(count as u64, Ordering::Relaxed);
        progress.update(counters.snapshot());
        if cancel.is_cancelled() {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    });
    match outcome {
        Ok(Some(digest)) => node.digest = Some(digest),
        Ok(None) => return,
        Err(error) => {
            node.digest = None;
            node.status = NodeStatus::Unreadable(reason(&error));
        }
    }
    counters.files_done.fetch_add(1, Ordering::Relaxed);
    progress.update(counters.snapshot());
}

/// Fills in every folder's digest from its children, children first.
///
/// # Arguments
/// * `node` (`&mut Node`): the node to fill in; files are left as they are.
/// * `algorithm` (`Algorithm`): the algorithm to combine with.
///
/// # Returns
/// `()`: results are stored on the nodes.
fn combine_node(node: &mut Node, algorithm: Algorithm) {
    if node.kind == NodeKind::File {
        return;
    }
    for child in node.children.iter_mut() {
        combine_node(child, algorithm);
    }
    node.digest = combine(algorithm, node.children.iter().map(|c| c.digest.as_ref()));
}

/// Removes every digest below and including a node.
///
/// # Arguments
/// * `node` (`&mut Node`): the node to clear.
///
/// # Returns
/// `()`: digests are set to `None`; statuses are untouched.
fn clear_digests(node: &mut Node) {
    node.digest = None;
    for child in node.children.iter_mut() {
        clear_digests(child);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::progress::NoProgress;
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
        let mut tree = build_single(dir.path(), &Options::default()).unwrap();
        let digest = tree
            .compute(&Options::default(), &NoProgress, &Cancel::new())
            .unwrap();
        let (a, b) = (sha256("alpha"), sha256("bravo"));
        assert_eq!(digest, combine(Algorithm::Sha256, [Some(&a), Some(&b)]));
        let root = dir.path().to_string_lossy().replace('\\', "/");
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
        let mut tree = build_single(dir.path(), &Options::default()).unwrap();
        assert_eq!(
            tree.compute(&Options::default(), &NoProgress, &Cancel::new())
                .unwrap(),
            None
        );
    }

    /// A file that disappears after the build gets a status and no digest, but
    /// stays in the legacy report as `undefined`, as v1 prints it.
    #[test]
    fn file_lost_after_build_is_reported_and_listed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gone.txt");
        fs::write(&path, "x").unwrap();
        let mut tree = build_single(&path, &Options::default()).unwrap();
        fs::remove_file(&path).unwrap();
        assert_eq!(
            tree.compute(&Options::default(), &NoProgress, &Cancel::new())
                .unwrap(),
            None
        );
        assert!(matches!(tree.root().status, NodeStatus::Unreadable(_)));
        assert!(tree.report_csv_legacy().ends_with(";undefined\n"));
        assert_eq!(tree.totals().unreadable, 1);
    }

    /// Computing again with another algorithm replaces every digest.
    #[test]
    fn compute_can_be_repeated() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("f"), "data").unwrap();
        let mut tree = build_single(dir.path(), &Options::default()).unwrap();
        let first = tree
            .compute(&Options::default(), &NoProgress, &Cancel::new())
            .unwrap()
            .unwrap();
        let md5 = tree
            .compute(&Options::new(Algorithm::Md5), &NoProgress, &Cancel::new())
            .unwrap()
            .unwrap();
        assert_eq!(first.as_str().len(), 64);
        assert_eq!(md5.as_str().len(), 32);
    }

    /// Makes a folder of `count` small files spread over a few subfolders.
    ///
    /// # Arguments
    /// * `root` (`&std::path::Path`): the folder to fill.
    /// * `count` (`usize`): how many files.
    ///
    /// # Returns
    /// `()`: the files exist on return.
    fn fill(root: &std::path::Path, count: usize) {
        for i in 0..count {
            let dir = root.join(format!("d{}", i % 7));
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join(format!("f{i}")), format!("content {i}")).unwrap();
        }
    }

    /// Parallel hashing gives the same digest as a single thread, and every
    /// node ends with a digest.
    #[test]
    fn parallel_and_single_thread_agree() {
        let dir = tempfile::tempdir().unwrap();
        fill(dir.path(), 300);
        let options = Options::default();
        let mut parallel = build_single(dir.path(), &Options::default()).unwrap();
        let wide = parallel
            .compute(&options, &NoProgress, &Cancel::new())
            .unwrap();
        let mut serial = build_single(dir.path(), &Options::default()).unwrap();
        let one = rayon::ThreadPoolBuilder::new()
            .num_threads(1)
            .build()
            .unwrap();
        let narrow = one
            .install(|| serial.compute(&options, &NoProgress, &Cancel::new()))
            .unwrap();
        assert!(wide.is_some());
        assert_eq!(wide, narrow);
        assert!(parallel.entries().all(|n| n.digest.is_some()));
        assert_eq!(parallel.report_csv_legacy(), serial.report_csv_legacy());
    }

    /// Progress ends at the totals, counts only grow within a thread's view of
    /// the final update, and the last call carries the final counts.
    #[test]
    fn progress_reaches_the_totals() {
        let dir = tempfile::tempdir().unwrap();
        fill(dir.path(), 40);
        let updates = std::sync::Mutex::new(Vec::new());
        let progress = |update: ProgressUpdate| updates.lock().unwrap().push(update);
        let mut tree = build_single(dir.path(), &Options::default()).unwrap();
        tree.compute(&Options::default(), &progress, &Cancel::new())
            .unwrap();
        let updates = updates.into_inner().unwrap();
        let bytes: u64 = tree.totals().bytes;
        let last = updates.last().unwrap();
        assert_eq!(*last, ProgressUpdate::new(40, 40, bytes, bytes));
        assert!(
            updates
                .iter()
                .all(|u| u.files_total == 40 && u.bytes_total == bytes)
        );
        assert!(updates.iter().map(|u| u.files_done).max() == Some(40));
    }

    /// Cancelling from inside a progress call stops the run with `Cancelled`
    /// and leaves no digests behind, even from an earlier computation.
    #[test]
    fn cancel_stops_and_clears() {
        let dir = tempfile::tempdir().unwrap();
        fill(dir.path(), 60);
        let mut tree = build_single(dir.path(), &Options::default()).unwrap();
        tree.compute(&Options::default(), &NoProgress, &Cancel::new())
            .unwrap();
        assert!(tree.root().digest.is_some());

        let cancel = Cancel::new();
        let trigger = cancel.clone();
        let progress = move |_update: ProgressUpdate| trigger.cancel();
        let result = tree.compute(&Options::default(), &progress, &cancel);
        assert_eq!(result, Err(Error::Cancelled));
        assert!(tree.entries().all(|n| n.digest.is_none()));
        assert!(tree.entries().all(|n| n.status == NodeStatus::Ok));

        let again = tree.compute(&Options::default(), &NoProgress, &Cancel::new());
        assert!(again.unwrap().is_some());
    }

    /// A switch that is already cancelled stops before any file is read.
    #[test]
    fn already_cancelled_reads_nothing() {
        let dir = tempfile::tempdir().unwrap();
        fill(dir.path(), 5);
        let mut tree = build_single(dir.path(), &Options::default()).unwrap();
        let cancel = Cancel::new();
        cancel.cancel();
        let seen = std::sync::atomic::AtomicBool::new(false);
        let progress = |_update: ProgressUpdate| seen.store(true, Ordering::Relaxed);
        assert_eq!(
            tree.compute(&Options::default(), &progress, &cancel),
            Err(Error::Cancelled)
        );
        assert!(!seen.load(Ordering::Relaxed));
    }

    /// Duplicates come from a computed tree only, and a single-file root has none.
    #[test]
    fn duplicates_need_a_computed_tree() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("one"), "same").unwrap();
        fs::write(dir.path().join("two"), "same").unwrap();
        let mut tree = build_single(dir.path(), &Options::default()).unwrap();
        assert!(tree.duplicates().is_empty());
        tree.compute(&Options::default(), &NoProgress, &Cancel::new())
            .unwrap();
        assert_eq!(tree.duplicates().len(), 1);

        let mut file = build_single(dir.path().join("one"), &Options::default()).unwrap();
        file.compute(&Options::default(), &NoProgress, &Cancel::new())
            .unwrap();
        assert!(file.duplicates().is_empty());
    }
}
