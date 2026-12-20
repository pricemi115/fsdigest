// SPDX-License-Identifier: MIT OR Apache-2.0

//! The error type for operations that cannot continue.
//!
//! A problem with one file or folder inside a tree is never an `Error`: it is
//! recorded on that node as a `NodeStatus`, so one bad file cannot abort a
//! scan. `Error` covers only what stops the whole operation.

use std::fmt;
use std::path::{Path, PathBuf};

/// A failure that stops an operation.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// A root path does not exist.
    NotFound(PathBuf),
    /// A root path exists but cannot be used (permissions, a broken link, a
    /// device or a pipe).
    NotReadable {
        /// The offending root path.
        path: PathBuf,
        /// Short lowercase explanation, such as `permission denied`.
        reason: String,
    },
    /// The algorithm name is not one of the six supported.
    UnknownAlgorithm(String),
    /// No path was given, or every path was empty.
    NoSources,
    /// The computation was cancelled before it finished.
    Cancelled,
    /// The paths hold more files and folders than the limit allows. Symbolic
    /// links to folders are followed and counted every time they are reached,
    /// so a few links can stand for billions of nodes.
    TooLarge {
        /// The limit that was exceeded.
        limit: u64,
    },
}

impl Error {
    /// Returns the stable machine-readable code for this error.
    ///
    /// # Returns
    /// `&'static str`: `not_found`, `io`, `usage`, `cancelled` or `too_large`, matching the
    /// `code` field of the command-line tool's JSON error record.
    pub fn code(&self) -> &'static str {
        match self {
            Error::NotFound(_) => "not_found",
            Error::NotReadable { .. } => "io",
            Error::UnknownAlgorithm(_) | Error::NoSources => "usage",
            Error::Cancelled => "cancelled",
            Error::TooLarge { .. } => "too_large",
        }
    }

    /// Returns the path the error is about, if there is one.
    ///
    /// # Returns
    /// `Option<&Path>`: the root path for `NotFound` and `NotReadable`,
    /// otherwise `None`.
    pub fn path(&self) -> Option<&Path> {
        match self {
            Error::NotFound(path) | Error::NotReadable { path, .. } => Some(path),
            Error::UnknownAlgorithm(_)
            | Error::NoSources
            | Error::Cancelled
            | Error::TooLarge { .. } => None,
        }
    }
}

impl fmt::Display for Error {
    /// Writes a one-line human-readable description.
    ///
    /// # Arguments
    /// * `f` (`&mut fmt::Formatter`): the destination.
    ///
    /// # Returns
    /// `fmt::Result`: `Ok` unless the destination fails.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotFound(path) => write!(f, "{}: no such file or folder", path.display()),
            Error::NotReadable { path, reason } => write!(f, "{}: {reason}", path.display()),
            Error::UnknownAlgorithm(name) => write!(
                f,
                "unknown algorithm '{name}' (expected md5, sha1, sha224, sha256, sha384 or sha512)"
            ),
            Error::NoSources => write!(f, "no path given"),
            Error::Cancelled => write!(f, "cancelled"),
            Error::TooLarge { limit } => {
                write!(
                    f,
                    "more than {limit} files and folders (links to folders count every time they are reached)"
                )
            }
        }
    }
}

impl std::error::Error for Error {}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each variant maps to its documented code and path.
    #[test]
    fn codes_and_paths() {
        let missing = Error::NotFound(PathBuf::from("a/b"));
        assert_eq!(missing.code(), "not_found");
        assert_eq!(missing.path(), Some(Path::new("a/b")));
        let locked = Error::NotReadable {
            path: PathBuf::from("c"),
            reason: "permission denied".to_string(),
        };
        assert_eq!(locked.code(), "io");
        assert_eq!(locked.to_string(), "c: permission denied");
        assert_eq!(Error::UnknownAlgorithm("x".into()).code(), "usage");
        assert_eq!(Error::NoSources.path(), None);
        assert_eq!(Error::Cancelled.code(), "cancelled");
        assert_eq!(Error::Cancelled.to_string(), "cancelled");
        let big = Error::TooLarge { limit: 5 };
        assert_eq!((big.code(), big.path()), ("too_large", None));
        assert!(big.to_string().contains("more than 5 files"));
    }

    /// The unknown-algorithm message names the bad value and the choices.
    #[test]
    fn unknown_algorithm_message_lists_choices() {
        let text = Error::UnknownAlgorithm("bogus".into()).to_string();
        assert!(text.contains("'bogus'") && text.contains("sha512"));
    }
}
