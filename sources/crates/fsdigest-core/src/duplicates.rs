// SPDX-License-Identifier: MIT OR Apache-2.0

//! Finding files and folders whose digests match.

use std::collections::HashMap;

use crate::digest::Digest;
use crate::node::{Node, NodeKind};

/// Nodes that share one digest.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct DuplicateGroup {
    /// The digest the members share.
    pub digest: Digest,
    /// The members' paths as reports print them, in tree order.
    pub paths: Vec<String>,
    /// `true` when the match is only a folder repeating its sole child. Such a
    /// folder's digest is its child's by the legacy rule, so the pair says
    /// nothing about copied content; a group is a pass-through when fewer than
    /// two of its members are not pass-through folders.
    pub passthrough: bool,
}

/// Tells whether a folder's digest is simply its only child's.
///
/// # Arguments
/// * `node` (`&Node`): any node.
///
/// # Returns
/// `bool`: `true` for a folder or batch with exactly one child that has a digest.
fn is_passthrough(node: &Node) -> bool {
    node.kind != NodeKind::File && node.children.iter().filter(|c| c.digest.is_some()).count() == 1
}

/// Groups the legacy-report nodes under `root` by digest.
///
/// # Arguments
/// * `root` (`&Node`): the root of a computed tree.
///
/// # Returns
/// `Vec<DuplicateGroup>`: groups of two or more, ordered by the first
/// appearance of their digest in pre-order.
pub(crate) fn find(root: &Node) -> Vec<DuplicateGroup> {
    struct Slot {
        digest: Digest,
        paths: Vec<String>,
        real: usize,
    }
    let mut slots: Vec<Slot> = Vec::new();
    let mut index: HashMap<&Digest, usize> = HashMap::new();
    for node in crate::node::Entries::new(root) {
        let Some(digest) = node.digest.as_ref().filter(|_| node.in_legacy_report) else {
            continue;
        };
        let at = *index.entry(digest).or_insert_with(|| {
            slots.push(Slot {
                digest: digest.clone(),
                paths: Vec::new(),
                real: 0,
            });
            slots.len() - 1
        });
        slots[at].paths.push(node.display_path());
        slots[at].real += usize::from(!is_passthrough(node));
    }
    slots
        .into_iter()
        .filter(|slot| slot.paths.len() > 1)
        .map(|slot| DuplicateGroup {
            digest: slot.digest,
            paths: slot.paths,
            passthrough: slot.real < 2,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use crate::progress::{Cancel, NoProgress};
    use crate::tree::{Options, Tree};
    use crate::walk::{build_batch, build_single};
    use std::fs;
    use std::path::Path;

    /// Builds files under `root` and returns the computed tree.
    ///
    /// # Arguments
    /// * `root` (`&Path`): the folder to fill.
    /// * `files` (`&[(&str, &str)]`): relative path and content pairs.
    ///
    /// # Returns
    /// `Tree`: the tree over `root`, with digests.
    fn computed(root: &Path, files: &[(&str, &str)]) -> Tree {
        for (name, content) in files {
            let path = root.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
        let mut tree = build_single(root, &Options::default()).unwrap();
        tree.compute(&Options::default(), &NoProgress, &Cancel::new())
            .unwrap();
        tree
    }

    /// Strips a prefix from a group's paths so assertions are readable.
    ///
    /// # Arguments
    /// * `paths` (`&[String]`): a group's paths.
    /// * `root` (`&Path`): the tree's root.
    ///
    /// # Returns
    /// `Vec<String>`: the paths relative to `root` (the root itself is `.`).
    fn relative(paths: &[String], root: &Path) -> Vec<String> {
        let root = root.to_string_lossy().replace('\\', "/");
        paths
            .iter()
            .map(|p| {
                p.strip_prefix(root.as_str())
                    .map_or(p.clone(), |r| r.trim_start_matches('/').to_string())
            })
            .map(|p| if p.is_empty() { ".".to_string() } else { p })
            .collect()
    }

    /// Identical folders and identical files form real groups in tree order,
    /// and a folder repeating its only child is flagged as a pass-through.
    #[test]
    fn real_and_passthrough_groups() {
        let dir = tempfile::tempdir().unwrap();
        let tree = computed(
            dir.path(),
            &[
                ("a/x.txt", "x"),
                ("a/y.txt", "y"),
                ("b/x.txt", "x"),
                ("b/y.txt", "y"),
                ("only/lone.txt", "lone"),
            ],
        );
        let groups = tree.duplicates();
        let shown: Vec<(Vec<String>, bool)> = groups
            .iter()
            .map(|g| (relative(&g.paths, dir.path()), g.passthrough))
            .collect();
        let want = |paths: &[&str], passthrough| {
            (
                paths.iter().map(|p| p.to_string()).collect::<Vec<_>>(),
                passthrough,
            )
        };
        assert_eq!(
            shown,
            [
                want(&["a", "b"], false),
                want(&["a/x.txt", "b/x.txt"], false),
                want(&["a/y.txt", "b/y.txt"], false),
                want(&["only", "only/lone.txt"], true),
            ]
        );
    }

    /// A chain of single-child folders collapses into one pass-through group,
    /// but a real copy elsewhere makes the group real.
    #[test]
    fn chains_and_copies() {
        let dir = tempfile::tempdir().unwrap();
        let chain = computed(dir.path(), &[("p/q/f.txt", "f")]);
        let groups = chain.duplicates();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].paths.len(), 4);
        assert!(groups[0].passthrough);

        let other = tempfile::tempdir().unwrap();
        let copied = computed(other.path(), &[("p/q/f.txt", "f"), ("copy.txt", "f")]);
        let group = &copied.duplicates()[0];
        assert!(!group.passthrough);
    }

    /// Folders with no digest are never grouped, and a batch is a pass-through
    /// of its sole element.
    #[test]
    fn empty_folders_and_batches() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("e1")).unwrap();
        fs::create_dir_all(dir.path().join("e2")).unwrap();
        let mut empty = build_single(dir.path(), &Options::default()).unwrap();
        empty
            .compute(&Options::default(), &NoProgress, &Cancel::new())
            .unwrap();
        assert!(empty.duplicates().is_empty());

        fs::write(dir.path().join("e1/f"), "f").unwrap();
        let mut batch = build_batch(&[dir.path().join("e1")], &Options::default()).unwrap();
        batch
            .compute(&Options::default(), &NoProgress, &Cancel::new())
            .unwrap();
        let groups = batch.duplicates();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].paths.len(), 3);
        assert!(groups[0].passthrough);
    }
}
