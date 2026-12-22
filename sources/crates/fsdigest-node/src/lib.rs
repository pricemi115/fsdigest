// SPDX-License-Identifier: MIT OR Apache-2.0

//! The Node.js binding for fsdigest.
//!
//! It exposes one asynchronous function, `hash`, that builds a tree for one
//! path (a string) or a batch of paths (an array), hashes it on Node's thread pool, and resolves to
//! a plain object: the root digest, one entry per file and folder, optional
//! duplicate groups and totals. The entries follow the `entry` records of the
//! command line's JSON lines format (see `docs/cli.md`), with camelCase names.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::time::Instant;

use fsdigest_core::{
    Algorithm, Cancel, Error, NoProgress, NodeKind, Options, build_batch, build_single,
};
use napi::Either;
use napi::bindgen_prelude::AsyncTask;
use napi::{Env, Status, Task};
use napi_derive::napi;

/// The default for `HashOptions.maxNodes`, the same as the command line's.
const DEFAULT_MAX_NODES: u64 = 5_000_000;

/// The largest whole number a JavaScript number holds exactly.
const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

/// Settings for `hash`.
#[napi(object)]
pub struct HashOptions {
    /// `md5`, `sha1`, `sha224`, `sha256` (the default), `sha384` or `sha512`.
    /// Case does not matter.
    pub algorithm: Option<String>,
    /// The most files and folders to build before giving up with a `too_large`
    /// error. Links to folders are followed and counted every time they are
    /// reached, so a few links can stand for billions of entries. The default
    /// is 5,000,000; `0` means no limit.
    pub max_nodes: Option<f64>,
    /// Also list nodes that share a digest. The default is `false`.
    pub duplicates: Option<bool>,
}

/// One file, folder or batch in the tree.
#[napi(object)]
pub struct HashEntry {
    /// `file`, `dir` or `batch`.
    #[napi(ts_type = "'file' | 'dir' | 'batch'")]
    pub kind: String,
    /// The path as given, joined with `/` on every platform.
    pub path: String,
    /// Depth below the root, which is 0.
    pub depth: u32,
    /// Size in bytes; 0 for folders.
    pub size: f64,
    /// The uppercase hex digest; absent if the node has none.
    pub digest: Option<String>,
    /// `ok`, `unreadable`, `cycle` or `skipped`.
    #[napi(ts_type = "'ok' | 'unreadable' | 'cycle' | 'skipped'")]
    pub status: String,
    /// Why the status is not `ok`; absent when it is.
    pub reason: Option<String>,
    /// The line grumptech-fs-hasher v1 writes for this node; absent if v1
    /// leaves the node out of its report.
    pub legacy_csv: Option<String>,
}

/// Nodes that share a digest.
#[napi(object)]
pub struct HashDuplicateGroup {
    /// The shared digest.
    pub digest: String,
    /// The paths of the nodes that have it, in tree order.
    pub paths: Vec<String>,
    /// `true` for a group that only repeats one child's digest, such as a
    /// folder holding a single file.
    pub passthrough: bool,
}

/// Counts over the tree.
#[napi(object)]
pub struct HashTotals {
    /// Files read.
    pub files: f64,
    /// Folders, including those with no digest.
    pub dirs: f64,
    /// Total size of the files read, in bytes.
    pub bytes: f64,
    /// Nodes that could not be read or were not followed.
    pub unreadable: f64,
}

/// What `hash` resolves to.
#[napi(object)]
pub struct HashResult {
    /// The algorithm used.
    pub algorithm: String,
    /// The root digest in uppercase hex; absent if nothing could be hashed.
    pub root_digest: Option<String>,
    /// Every node, parents before children, siblings in the order the digest
    /// rule uses.
    pub entries: Vec<HashEntry>,
    /// The duplicate groups, present only when `duplicates` was requested.
    pub duplicates: Option<Vec<HashDuplicateGroup>>,
    /// Counts over the tree.
    pub totals: HashTotals,
    /// Milliseconds the work took.
    pub elapsed_ms: f64,
}

/// What to hash: one path as itself, or a list of paths as a batch.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Source {
    /// A single file or folder.
    One(String),
    /// A batch; a batch of one path is still a batch, as in grumptech-fs-hasher.
    Many(Vec<String>),
}

/// The work `hash` hands to Node's thread pool.
pub struct HashTask {
    /// What to hash.
    source: Source,
    /// The caller's options.
    options: Option<HashOptions>,
}

/// Turns a core error into a JavaScript error.
///
/// The message starts with the core's stable error code and a colon, such as
/// `too_large: more than 5 files and folders ...`, so callers can tell the
/// failures apart. The status is `InvalidArg` for a missing path, an I/O error
/// or bad input, `Cancelled` for a cancelled run and `GenericFailure` for a
/// tree over the node limit.
///
/// # Arguments
/// * `error` (`Error`): the core's error.
///
/// # Returns
/// `napi::Error`: the error to reject with.
fn failure(error: Error) -> napi::Error {
    let status = match error {
        Error::Cancelled => Status::Cancelled,
        Error::TooLarge { .. } => Status::GenericFailure,
        _ => Status::InvalidArg,
    };
    napi::Error::new(status, format!("{}: {}", error.code(), error))
}

/// Reads the `maxNodes` option.
///
/// # Arguments
/// * `value` (`Option<f64>`): what the caller passed.
///
/// # Returns
/// `Result<Option<u64>, napi::Error>`: the limit, `None` for no limit.
///
/// # Errors
/// `InvalidArg` unless the value is a whole number from 0 to 2^53 - 1.
fn node_limit(value: Option<f64>) -> Result<Option<u64>, napi::Error> {
    match value {
        None => Ok(Some(DEFAULT_MAX_NODES)),
        Some(n) if n.is_finite() && n.fract() == 0.0 && (0.0..=MAX_SAFE_INTEGER).contains(&n) => {
            Ok(if n == 0.0 { None } else { Some(n as u64) })
        }
        Some(n) => Err(napi::Error::new(
            Status::InvalidArg,
            format!("usage: maxNodes must be a whole number from 0 to 2^53 - 1, not {n}"),
        )),
    }
}

/// Converts a count to the number JavaScript receives.
///
/// # Arguments
/// * `value` (`u64`): the count.
///
/// # Returns
/// `f64`: the same count, exact up to 2^53.
fn number(value: u64) -> f64 {
    value as f64
}

/// Runs work on a pool thread, turning a panic into an error.
///
/// A panic that unwinds out of a Node-API worker would abort the whole Node
/// process, so it is caught here and reported as a rejection instead.
///
/// # Arguments
/// * `work` (`impl FnOnce() -> Result<T, napi::Error>`): the work to run.
///
/// # Returns
/// `Result<T, napi::Error>`: what the work returned, or an `internal` error if
/// it panicked.
fn guarded<T>(work: impl FnOnce() -> Result<T, napi::Error>) -> Result<T, napi::Error> {
    catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|_| {
        Err(napi::Error::new(
            Status::GenericFailure,
            "internal: the hashing thread failed unexpectedly",
        ))
    })
}

/// Hashes the paths and gathers the result.
///
/// # Arguments
/// * `source` (`&Source`): one path hashed as itself, or a batch.
/// * `options` (`Option<&HashOptions>`): the caller's options.
///
/// # Returns
/// `Result<HashResult, napi::Error>`: the digest, entries and totals.
///
/// # Errors
/// `InvalidArg` for an unknown algorithm, a bad `maxNodes`, no paths, a path
/// that does not exist or an I/O error; `GenericFailure` for a tree over the
/// node limit.
fn run(source: &Source, options: Option<&HashOptions>) -> Result<HashResult, napi::Error> {
    let started = Instant::now();
    let algorithm = match options.and_then(|o| o.algorithm.as_deref()) {
        Some(name) => Algorithm::parse(name).map_err(failure)?,
        None => Algorithm::default(),
    };
    let mut core = Options::new(algorithm);
    core.max_nodes = node_limit(options.and_then(|o| o.max_nodes))?;
    let wanted = options.and_then(|o| o.duplicates).unwrap_or(false);

    let mut tree = match source {
        Source::One(path) => build_single(path, &core),
        Source::Many(paths) => {
            let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
            build_batch(&paths, &core)
        }
    }
    .map_err(failure)?;
    tree.compute(&core, &NoProgress, &Cancel::new())
        .map_err(failure)?;

    let entries = tree
        .entries()
        .map(|node| HashEntry {
            kind: match node.kind {
                NodeKind::File => "file",
                NodeKind::Directory => "dir",
                NodeKind::Batch => "batch",
            }
            .to_string(),
            path: node.display_path(),
            depth: node.depth,
            size: number(node.size),
            digest: node.digest.as_ref().map(|d| d.as_str().to_string()),
            status: node.status.name().to_string(),
            reason: node.status.reason(),
            legacy_csv: node.legacy_csv_line(),
        })
        .collect();
    let duplicates = wanted.then(|| {
        tree.duplicates()
            .into_iter()
            .map(|group| HashDuplicateGroup {
                digest: group.digest.as_str().to_string(),
                paths: group.paths,
                passthrough: group.passthrough,
            })
            .collect()
    });
    let totals = tree.totals();
    Ok(HashResult {
        algorithm: algorithm.name().to_string(),
        root_digest: tree.root().digest.as_ref().map(|d| d.as_str().to_string()),
        entries,
        duplicates,
        totals: HashTotals {
            files: number(totals.files),
            dirs: number(totals.dirs),
            bytes: number(totals.bytes),
            unreadable: number(totals.unreadable),
        },
        elapsed_ms: started.elapsed().as_secs_f64() * 1000.0,
    })
}

impl Task for HashTask {
    type Output = HashResult;
    type JsValue = HashResult;

    /// Runs the hash on a thread of Node's pool.
    ///
    /// # Returns
    /// `napi::Result<HashResult>`: the result, which rejects the promise on error.
    fn compute(&mut self) -> napi::Result<HashResult> {
        guarded(|| run(&self.source, self.options.as_ref()))
    }

    /// Hands the finished result to JavaScript.
    ///
    /// # Arguments
    /// * `_env` (`Env`): the JavaScript environment, not needed here.
    /// * `output` (`HashResult`): what `compute` produced.
    ///
    /// # Returns
    /// `napi::Result<HashResult>`: the same result.
    fn resolve(&mut self, _env: Env, output: HashResult) -> napi::Result<HashResult> {
        Ok(output)
    }
}

/// Hashes files and folders without blocking the event loop.
///
/// A string is hashed as itself. An array is hashed as a batch, even an array
/// of one path, as grumptech-fs-hasher does. Names and folder structure never
/// change a digest.
///
/// @param paths - A file or folder, or an array of them.
/// @param options - Algorithm, node limit and duplicate listing.
/// @param signal - An already-aborted signal rejects the call with an
///   `AbortError`; a call that has started cannot be stopped.
/// @returns A promise for the digest, the entries and the totals. A failure
///   inside the engine rejects with an error whose message starts with a code
///   and a colon: `not_found`, `io`, `usage`, `too_large` or `internal`. When
///   several roots of a batch are unusable, the code is the first one's and
///   the message lists them all.
///   Arguments of the wrong type throw before a promise exists.
#[napi(ts_return_type = "Promise<HashResult>")]
pub fn hash(
    paths: Either<String, Vec<String>>,
    options: Option<HashOptions>,
    signal: Option<napi::bindgen_prelude::AbortSignal>,
) -> AsyncTask<HashTask> {
    let source = match paths {
        Either::A(path) => Source::One(path),
        Either::B(paths) => Source::Many(paths),
    };
    AsyncTask::with_optional_signal(HashTask { source, options }, signal)
}

/// The library version, the same string the command line reports.
///
/// @returns The version, such as `0.1.0`.
#[napi]
pub fn version() -> String {
    fsdigest_core::VERSION.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// Builds options with only the algorithm set.
    ///
    /// # Arguments
    /// * `algorithm` (`&str`): the algorithm name.
    ///
    /// # Returns
    /// `HashOptions`: options with every other field unset.
    fn with_algorithm(algorithm: &str) -> HashOptions {
        HashOptions {
            algorithm: Some(algorithm.to_string()),
            max_nodes: None,
            duplicates: None,
        }
    }

    /// Wraps a path as a single source.
    ///
    /// # Arguments
    /// * `path` (`&std::path::Path`): the path.
    ///
    /// # Returns
    /// `Source`: the path as `Source::One`.
    fn one(path: &std::path::Path) -> Source {
        Source::One(path.to_string_lossy().into_owned())
    }

    /// A panic on the worker becomes an `internal` error instead of unwinding.
    #[test]
    fn a_panic_becomes_an_error() {
        let failed: Result<u8, napi::Error> = guarded(|| panic!("boom"));
        let message = failed.err().unwrap().reason;
        assert!(message.starts_with("internal: "), "{message}");
        assert_eq!(guarded(|| Ok::<u8, napi::Error>(7)).unwrap(), 7);
    }

    /// A batch of one path is a batch, not the path itself, while a string is
    /// the path itself.
    #[test]
    fn batch_of_one_is_a_batch() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "hello").unwrap();
        let path = dir.path().to_string_lossy().into_owned();
        let single = run(&Source::One(path.clone()), None).unwrap();
        let batch = run(&Source::Many(vec![path]), None).unwrap();
        assert_eq!(single.entries[0].kind, "dir");
        assert_eq!(batch.entries[0].kind, "batch");
        assert_eq!(batch.entries.len(), single.entries.len() + 1);
    }

    /// The limit is 5,000,000 by default, 0 lifts it, and anything that is not
    /// a whole number in range is refused.
    #[test]
    fn node_limit_rules() {
        assert_eq!(node_limit(None).unwrap(), Some(DEFAULT_MAX_NODES));
        assert_eq!(node_limit(Some(0.0)).unwrap(), None);
        assert_eq!(node_limit(Some(12.0)).unwrap(), Some(12));
        for bad in [-1.0, 1.5, f64::NAN, f64::INFINITY, 1e300] {
            let error = node_limit(Some(bad)).unwrap_err();
            assert!(error.reason.starts_with("usage: maxNodes"), "{error}");
        }
    }

    /// An unknown algorithm is a usage error with the stable code in front.
    #[test]
    fn unknown_algorithm() {
        let error = run(
            &Source::One("x".to_string()),
            Some(&with_algorithm("crc32")),
        )
        .err()
        .unwrap();
        assert!(error.reason.starts_with("usage: "), "{}", error.reason);
    }

    /// A missing path and an empty list are refused with their codes.
    #[test]
    fn missing_path_and_no_paths() {
        let error = run(&Source::One("/no/such/path/fsdigest".to_string()), None)
            .err()
            .unwrap();
        assert!(error.reason.starts_with("not_found: "), "{}", error.reason);
        let error = run(&Source::Many(Vec::new()), None).err().unwrap();
        assert!(error.reason.starts_with("usage: "), "{}", error.reason);
    }

    /// Every unusable root of a batch appears in the one message.
    #[test]
    fn a_batch_names_every_missing_root() {
        let error = run(
            &Source::Many(vec![
                "/no/such/path/one".to_string(),
                "/no/such/path/two".to_string(),
            ]),
            None,
        )
        .err()
        .unwrap();
        assert!(error.reason.starts_with("not_found: "), "{}", error.reason);
        assert!(
            error.reason.contains("path/one") && error.reason.contains("path/two"),
            "{}",
            error.reason
        );
    }

    /// A small tree gives the entries, totals and duplicate groups.
    #[test]
    fn hashes_a_tree() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "hello").unwrap();
        fs::write(dir.path().join("b.txt"), "hello").unwrap();
        let options = HashOptions {
            algorithm: None,
            max_nodes: None,
            duplicates: Some(true),
        };
        let result = run(&one(dir.path()), Some(&options)).unwrap();
        assert_eq!(result.algorithm, "sha256");
        assert_eq!(result.entries.len(), 3);
        assert_eq!(result.entries[0].kind, "dir");
        assert_eq!(result.totals.files, 2.0);
        assert_eq!(result.totals.bytes, 10.0);
        let groups = result.duplicates.unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].paths.len(), 2);
        assert_eq!(
            result.entries[1].digest.as_deref(),
            Some("2CF24DBA5FB0A30E26E83B2AC5B9E29E1B161E5C1FA7425E73043362938B9824")
        );
    }

    /// A tree over the limit fails with the `too_large` code.
    #[test]
    fn too_large() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["a", "b", "c"] {
            fs::write(dir.path().join(name), name).unwrap();
        }
        let options = HashOptions {
            algorithm: None,
            max_nodes: Some(2.0),
            duplicates: None,
        };
        let error = run(&one(dir.path()), Some(&options)).err().unwrap();
        assert!(error.reason.starts_with("too_large: "), "{}", error.reason);
    }
}
