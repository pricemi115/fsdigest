// SPDX-License-Identifier: MIT OR Apache-2.0

//! The fsdigest core library.
//!
//! This crate holds the hashing engine shared by the command-line tool and by
//! every language binding. It builds a tree of the files and folders under one
//! or more paths, hashes every file, and combines the digests with the legacy
//! rule: a folder's digest is the hash of its children's sorted digests, so
//! names and folder structure never change a digest. The rule reproduces
//! grumptech-fs-hasher v1.1.2; see `docs/legacy-digest.md` in the repository.
//!
//! Symbolic links to folders are followed and counted each time they are
//! reached, so a few links can expand into billions of nodes. Set
//! `Options::max_nodes` when scanning folders you do not trust.
//!
//! ```no_run
//! use std::path::Path;
//! use fsdigest_core::{build_single, Cancel, NoProgress, Options};
//!
//! let options = Options::default();
//! let mut tree = build_single(Path::new("some/folder"), &options)?;
//! let root = tree.compute(&options, &NoProgress, &Cancel::new())?;
//! println!("{}", root.map_or("(none)".to_string(), |d| d.to_string()));
//! # Ok::<(), fsdigest_core::Error>(())
//! ```

mod algorithm;
mod digest;
mod duplicates;
mod error;
mod hash;
mod node;
mod progress;
mod tree;
mod walk;

pub use algorithm::Algorithm;
pub use digest::Digest;
pub use duplicates::DuplicateGroup;
pub use error::Error;
pub use node::{CycleKind, Entries, Node, NodeKind, NodeStatus};
pub use progress::{Cancel, NoProgress, Progress, ProgressUpdate};
pub use tree::{Mode, Options, Totals, Tree};
pub use walk::{build_batch, build_single};

/// The library version, the same string every binding reports.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
