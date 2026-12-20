// SPDX-License-Identifier: MIT OR Apache-2.0

//! Command-line argument parsing, written by hand on `std::env::args_os`.

use std::ffi::OsString;
use std::path::PathBuf;

use fsdigest_core::Algorithm;

/// How results are printed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Format {
    /// An indented listing for people.
    #[default]
    Tree,
    /// One JSON object per line, for programs.
    Jsonl,
    /// grumptech-fs-hasher v1's CSV report.
    CsvLegacy,
}

/// A request to hash paths.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    /// The hash algorithm.
    pub algorithm: Algorithm,
    /// The output format.
    pub format: Format,
    /// One path hashes as itself; two or more hash as a batch.
    pub paths: Vec<PathBuf>,
    /// Whether to write progress records to standard error.
    pub progress: bool,
    /// Whether to list nodes that share a digest.
    pub dups: bool,
    /// The most files and folders to build before giving up, or `None` for no
    /// limit.
    pub max_nodes: Option<u64>,
}

/// The default for `--max-nodes`: five million nodes. That is more than the
/// files on a typical computer, and far fewer than a symlink-expansion attack
/// would ask for. Each node takes about 150 bytes plus the length of its path,
/// so the limit allows roughly a gigabyte for ordinary trees, and more when
/// paths are very long.
pub const DEFAULT_MAX_NODES: u64 = 5_000_000;

/// What the command line asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Hash the paths.
    Run(Run),
    /// Print the usage text.
    Help,
    /// Print the version.
    Version,
}

/// A command line that cannot be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsageError {
    /// What is wrong.
    pub message: String,
    /// The output format chosen before the problem, so the error can be
    /// written the way the caller expects.
    pub format: Format,
}

/// The usage text printed by `--help`.
pub const USAGE: &str = "\
Usage: fsdigest [OPTIONS] [--] <path>...

Computes a content digest of files and folders. One path is hashed as itself;
several paths are hashed together as a batch. Names and folder structure never
change a digest (the grumptech-fs-hasher v1 rule).

Options:
  --alg <name>      md5, sha1, sha224, sha256 (default), sha384 or sha512
  --format <name>   tree (default), jsonl or csv-legacy
  --dups            also list files and folders that share a digest
  --max-nodes <n>   stop if the paths hold more than n files and folders
                    (default 5000000; 0 means no limit). Links to folders are
                    counted each time they are reached, so this stops a few
                    links from expanding into billions of entries.
  --progress        write progress records (JSON lines) to standard error
  --version, -V     print the version and exit
  --help, -h        print this help and exit

Exit status: 0 success; 1 done, but some files could not be read or a link
loop was skipped; 2 usage or fatal error; 130 cancelled with Ctrl+C.
";

/// Parses the arguments after the program name.
///
/// Both `--alg sha256` and `--alg=sha256` work. `--` ends the options, so a
/// path may start with `-`.
///
/// # Arguments
/// * `args` (`impl IntoIterator<Item = OsString>`): the arguments, without the
///   program name. Option values must be valid UTF-8; paths need not be.
///
/// # Returns
/// `Result<Command, UsageError>`: what was asked for.
///
/// # Errors
/// `UsageError` for an unknown option, a missing or bad option value, or no path.
pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Command, UsageError> {
    let mut algorithm = Algorithm::default();
    let mut format = Format::default();
    let mut paths: Vec<PathBuf> = Vec::new();
    let mut options_done = false;
    let mut progress = false;
    let mut dups = false;
    let mut max_nodes = Some(DEFAULT_MAX_NODES);
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let fail = |message: String, format: Format| UsageError { message, format };
        let text = arg.to_str().filter(|_| !options_done && arg != "-");
        let Some(text) = text.filter(|t| t.starts_with('-')) else {
            paths.push(PathBuf::from(arg));
            continue;
        };
        if text == "--" {
            options_done = true;
            continue;
        }
        let (name, inline) = match text.split_once('=') {
            Some((name, value)) if name.starts_with("--") => (name, Some(value.to_string())),
            _ => (text, None),
        };
        match name {
            "--help" | "-h" | "--version" | "-V" => {
                if inline.is_some() {
                    return Err(fail(format!("{name} takes no value"), format));
                }
                return Ok(if name.ends_with("help") || name == "-h" {
                    Command::Help
                } else {
                    Command::Version
                });
            }
            "--progress" | "--dups" => {
                if inline.is_some() {
                    return Err(fail(format!("{name} takes no value"), format));
                }
                if name == "--progress" {
                    progress = true;
                } else {
                    dups = true;
                }
            }
            "--alg" | "--format" | "--max-nodes" => {
                let value = match inline {
                    Some(value) => value,
                    None => args
                        .next()
                        .ok_or_else(|| fail(format!("{name} needs a value"), format))?
                        .into_string()
                        .map_err(|_| {
                            fail(format!("the value of {name} is not valid text"), format)
                        })?,
                };
                if name == "--alg" {
                    algorithm =
                        Algorithm::parse(&value).map_err(|e| fail(e.to_string(), format))?;
                } else if name == "--max-nodes" {
                    max_nodes = match value.parse::<u64>() {
                        Ok(0) => None,
                        Ok(count) => Some(count),
                        Err(_) => {
                            return Err(fail(
                                format!("--max-nodes needs a whole number, not '{value}'"),
                                format,
                            ));
                        }
                    };
                } else {
                    format = match value.as_str() {
                        "tree" => Format::Tree,
                        "jsonl" => Format::Jsonl,
                        "csv-legacy" => Format::CsvLegacy,
                        _ => {
                            return Err(fail(
                                format!(
                                    "unknown format '{value}' (expected tree, jsonl or csv-legacy)"
                                ),
                                format,
                            ));
                        }
                    };
                }
            }
            _ => return Err(fail(format!("unknown option '{text}'"), format)),
        }
    }
    if paths.is_empty() {
        return Err(UsageError {
            message: "no path given".to_string(),
            format,
        });
    }
    if dups && format == Format::CsvLegacy {
        return Err(UsageError {
            message:
                "--dups cannot be combined with --format csv-legacy, which is v1's exact report"
                    .to_string(),
            format,
        });
    }
    Ok(Command::Run(Run {
        algorithm,
        format,
        paths,
        progress,
        dups,
        max_nodes,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Parses string arguments.
    ///
    /// # Arguments
    /// * `args` (`&[&str]`): the arguments.
    ///
    /// # Returns
    /// `Result<Command, UsageError>`: the parse result.
    fn p(args: &[&str]) -> Result<Command, UsageError> {
        parse(args.iter().map(OsString::from))
    }

    /// `--progress` and `--dups` are switches that take no value.
    #[test]
    fn switches() {
        let Command::Run(run) = p(&["--dups", "--progress", "x"]).unwrap() else {
            panic!("not a run")
        };
        assert!(run.dups && run.progress);
        assert!(
            p(&["--progress=1", "x"])
                .unwrap_err()
                .message
                .contains("takes no value")
        );
        assert!(
            p(&["--dups=yes", "x"])
                .unwrap_err()
                .message
                .contains("takes no value")
        );
    }

    /// Duplicates cannot be added to v1's exact report, in either option order.
    #[test]
    fn dups_conflict_with_csv_legacy() {
        let orders: [&[&str]; 2] = [
            &["--dups", "--format", "csv-legacy", "x"],
            &["--format=csv-legacy", "--dups", "x"],
        ];
        for args in orders {
            let error = p(args).unwrap_err();
            assert!(error.message.contains("csv-legacy"), "{}", error.message);
            assert_eq!(error.format, Format::CsvLegacy);
        }
        assert!(p(&["--dups", "--format", "jsonl", "x"]).is_ok());
    }

    /// `--max-nodes` takes a number, with 0 meaning no limit, and the default
    /// is the documented one.
    #[test]
    fn max_nodes() {
        let get = |args: &[&str]| match p(args).unwrap() {
            Command::Run(run) => run.max_nodes,
            other => panic!("not a run: {other:?}"),
        };
        assert_eq!(get(&["x"]), Some(DEFAULT_MAX_NODES));
        assert_eq!(get(&["--max-nodes", "50", "x"]), Some(50));
        assert_eq!(get(&["--max-nodes=0", "x"]), None);
        for bad in ["-1", "ten", "1.5", ""] {
            let error = p(&["--max-nodes", bad, "x"]).unwrap_err();
            assert!(error.message.contains("whole number"), "{}", error.message);
        }
        assert!(
            p(&["--max-nodes"])
                .unwrap_err()
                .message
                .contains("needs a value")
        );
    }

    /// A bare path uses the defaults.
    #[test]
    fn defaults() {
        let Command::Run(run) = p(&["x"]).unwrap() else {
            panic!("not a run")
        };
        assert_eq!(run.algorithm, Algorithm::Sha256);
        assert!(!run.progress && !run.dups);
        assert_eq!(run.format, Format::Tree);
        assert_eq!(run.paths, [PathBuf::from("x")]);
    }

    /// Options work with a space or an equals sign, in any order, and several
    /// paths are kept in order.
    #[test]
    fn options_and_paths() {
        let Command::Run(run) = p(&["--alg=md5", "a", "--format", "jsonl", "b"]).unwrap() else {
            panic!("not a run")
        };
        assert_eq!((run.algorithm, run.format), (Algorithm::Md5, Format::Jsonl));
        assert_eq!(run.paths, [PathBuf::from("a"), PathBuf::from("b")]);
    }

    /// `--` lets a path start with a dash; a lone `-` is a path.
    #[test]
    fn double_dash_and_lone_dash() {
        let Command::Run(run) = p(&["--", "--alg", "-"]).unwrap() else {
            panic!("not a run")
        };
        assert_eq!(run.paths, [PathBuf::from("--alg"), PathBuf::from("-")]);
        let Command::Run(run) = p(&["-"]).unwrap() else {
            panic!("not a run")
        };
        assert_eq!(run.paths, [PathBuf::from("-")]);
    }

    /// Help and version win as soon as they are seen.
    #[test]
    fn help_and_version() {
        assert_eq!(p(&["--help"]).unwrap(), Command::Help);
        assert_eq!(p(&["x", "-h"]).unwrap(), Command::Help);
        assert_eq!(p(&["--version"]).unwrap(), Command::Version);
        assert_eq!(p(&["-V"]).unwrap(), Command::Version);
    }

    /// Problems are usage errors that remember the format chosen so far.
    #[test]
    fn errors() {
        assert!(p(&[]).unwrap_err().message.contains("no path"));
        assert!(p(&["--alg"]).unwrap_err().message.contains("needs a value"));
        assert!(
            p(&["--help=x"])
                .unwrap_err()
                .message
                .contains("takes no value")
        );
        assert!(
            p(&["--=x", "y"])
                .unwrap_err()
                .message
                .contains("unknown option '--=x'")
        );
        assert!(
            p(&["--alg", "bogus", "x"])
                .unwrap_err()
                .message
                .contains("unknown algorithm")
        );
        assert!(
            p(&["--format=xml", "x"])
                .unwrap_err()
                .message
                .contains("unknown format")
        );
        assert!(
            p(&["--verbose", "x"])
                .unwrap_err()
                .message
                .contains("unknown option '--verbose'")
        );
        assert!(
            p(&["-q", "x"])
                .unwrap_err()
                .message
                .contains("unknown option '-q'")
        );
        assert_eq!(
            p(&["--format", "jsonl", "--bogus"]).unwrap_err().format,
            Format::Jsonl
        );
    }
}
