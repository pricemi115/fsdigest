// SPDX-License-Identifier: MIT OR Apache-2.0

//! The `fsdigest` command-line entry point.
//!
//! Parses the arguments, builds and hashes the tree with `fsdigest-core`, and
//! prints it as a listing, as JSON lines or as v1's CSV report.
//!
//! Exit status: 0 on success; 1 when everything was hashed but some nodes could
//! not be read or a link loop was skipped; 2 for a usage or fatal error; 130
//! when Ctrl+C cancelled the run (Unix; elsewhere Ctrl+C ends the process).

mod args;
mod interrupt;
mod json;
mod output;

use std::ffi::OsString;
use std::io::{self, BufWriter, Write};
use std::process::ExitCode;
use std::sync::Mutex;
use std::time::Instant;

use args::{Command, Format, Run};
use fsdigest_core::{
    Cancel, DuplicateGroup, Error, NoProgress, Options, Progress, ProgressUpdate, build_batch,
    build_single,
};

/// The version line printed by `--version`: this tool's version and build number.
const VERSION_LINE: &str = concat!(
    "fsdigest ",
    env!("CARGO_PKG_VERSION"),
    " (build ",
    env!("FSDIGEST_BUILD"),
    ")"
);

/// Program entry point.
///
/// # Returns
/// `ExitCode`: 0, 1, 2 or 130 as described in the file header.
fn main() -> ExitCode {
    ExitCode::from(run(std::env::args_os().skip(1)))
}

/// Runs the tool for a list of arguments.
///
/// # Arguments
/// * `args` (`impl IntoIterator<Item = OsString>`): the arguments after the
///   program name.
///
/// # Returns
/// `u8`: the exit status.
fn run(args: impl IntoIterator<Item = OsString>) -> u8 {
    match args::parse(args) {
        Ok(Command::Help) => print_line(args::USAGE.trim_end()),
        Ok(Command::Version) => print_line(VERSION_LINE),
        Ok(Command::Run(request)) => execute(&request),
        Err(error) => {
            report_error(error.format, "usage", &error.message, None);
            2
        }
    }
}

/// Prints one line to standard output.
///
/// # Arguments
/// * `text` (`&str`): the line, without a newline.
///
/// # Returns
/// `u8`: 0 on success, 2 if standard output cannot be written.
fn print_line(text: &str) -> u8 {
    match writeln!(io::stdout(), "{text}") {
        Ok(()) => 0,
        Err(_) => 2,
    }
}

/// Writes an error to standard error: a JSON record for `--format jsonl`,
/// plain text otherwise.
///
/// # Arguments
/// * `format` (`Format`): the requested output format.
/// * `code` (`&str`): the machine-readable error code.
/// * `message` (`&str`): the description.
/// * `path` (`Option<&str>`): the path concerned, if any.
///
/// # Returns
/// `()`: nothing; a failure to write is ignored, as there is nowhere to report it.
fn report_error(format: Format, code: &str, message: &str, path: Option<&str>) {
    let mut stderr = io::stderr();
    let _ = match format {
        Format::Jsonl => writeln!(stderr, "{}", output::error_line(code, message, path)),
        _ => writeln!(stderr, "fsdigest: {}", output::visible(message)),
    };
}

/// The least time between two progress records, in milliseconds.
const PROGRESS_INTERVAL_MS: u64 = 250;

/// What the progress writer remembers between updates.
struct ProgressState {
    last_ms: Option<u64>,
    last: Option<ProgressUpdate>,
}

impl ProgressState {
    /// Decides whether an update should be written, and what to write.
    ///
    /// A record is due if it is the first, if `PROGRESS_INTERVAL_MS` has
    /// passed since the last one written, or if every file is done; a record
    /// that would repeat the previous one is never written. Threads can
    /// deliver updates slightly out of order, so each count is kept at the
    /// largest value seen and the numbers written never go back.
    ///
    /// # Arguments
    /// * `update` (`ProgressUpdate`): the latest counts.
    /// * `now_ms` (`u64`): milliseconds since the writer started.
    ///
    /// # Returns
    /// `Option<ProgressUpdate>`: the counts to write, or `None` to stay quiet.
    fn next(&mut self, update: ProgressUpdate, now_ms: u64) -> Option<ProgressUpdate> {
        let merged = match self.last {
            Some(last) => ProgressUpdate::new(
                update.files_done.max(last.files_done),
                update.files_total,
                update.bytes_done.max(last.bytes_done),
                update.bytes_total,
            ),
            None => update,
        };
        let due = match self.last_ms {
            None => true,
            Some(last_ms) => {
                now_ms.saturating_sub(last_ms) >= PROGRESS_INTERVAL_MS
                    || merged.files_done == merged.files_total
            }
        };
        if !due || self.last == Some(merged) {
            return None;
        }
        self.last_ms = Some(now_ms);
        self.last = Some(merged);
        Some(merged)
    }
}

/// Writes throttled progress records to standard error. The record is written
/// while the lock is held, so lines come out whole and in order; a reader that
/// never drains standard error will eventually stall hashing.
struct ProgressLines {
    started: Instant,
    state: Mutex<ProgressState>,
}

impl ProgressLines {
    /// Starts the clock.
    ///
    /// # Returns
    /// `ProgressLines`: nothing has been written yet.
    fn new() -> ProgressLines {
        ProgressLines {
            started: Instant::now(),
            state: Mutex::new(ProgressState {
                last_ms: None,
                last: None,
            }),
        }
    }
}

impl Progress for ProgressLines {
    /// Writes a progress record if `ProgressState::next` says one is due.
    ///
    /// # Arguments
    /// * `update` (`ProgressUpdate`): the latest counts.
    fn update(&self, update: ProgressUpdate) {
        let now = u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        if let Some(record) = state.next(update, now) {
            let _ = writeln!(io::stderr().lock(), "{}", output::progress_line(record));
        }
    }
}

/// Builds, hashes and prints.
///
/// # Arguments
/// * `request` (`&Run`): the algorithm, format, paths and extras.
///
/// # Returns
/// `u8`: 0 if everything was read, 1 if some nodes were not, 2 on a fatal
/// error or if output could not be written, 130 if cancelled.
fn execute(request: &Run) -> u8 {
    let started = Instant::now();
    let mut options = Options::new(request.algorithm);
    options.max_nodes = request.max_nodes;
    let built = match request.paths.as_slice() {
        [only] => build_single(only, &options),
        many => build_batch(many, &options),
    };
    let mut tree = match built {
        Ok(tree) => tree,
        Err(error) => {
            for cause in error.causes() {
                let path = cause.path().map(|p| p.to_string_lossy().into_owned());
                let mut message = cause.to_string();
                if matches!(cause, Error::TooLarge { .. }) {
                    message.push_str("; raise the limit with --max-nodes <n>, or use 0 for none");
                }
                report_error(request.format, cause.code(), &message, path.as_deref());
            }
            return 2;
        }
    };
    let cancel = Cancel::new();
    let (computed, interrupted) = {
        let watch = interrupt::Watch::start(&cancel);
        let computed = if request.progress {
            tree.compute(&options, &ProgressLines::new(), &cancel)
        } else {
            tree.compute(&options, &NoProgress, &cancel)
        };
        (computed, watch.finish())
    };
    let computed = if interrupted {
        Err(Error::Cancelled)
    } else {
        computed
    };
    match computed {
        Ok(_) => {}
        Err(Error::Cancelled) => {
            report_error(request.format, "cancelled", "cancelled", None);
            return 130;
        }
        Err(error) => {
            report_error(request.format, error.code(), &error.to_string(), None);
            return 2;
        }
    }
    let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let duplicates: Option<Vec<DuplicateGroup>> = request.dups.then(|| tree.duplicates());

    let mut out = BufWriter::new(io::stdout().lock());
    let written = match request.format {
        Format::Tree => output::write_tree(&mut out, &tree, duplicates.as_deref()),
        Format::Jsonl => output::write_jsonl(
            &mut out,
            &tree,
            request.algorithm,
            duplicates.as_deref(),
            elapsed_ms,
        ),
        Format::CsvLegacy => output::write_csv_legacy(&mut out, &tree),
    }
    .and_then(|()| out.flush());
    exit_status(written, tree.totals().unreadable > 0)
}

/// Decides the exit status once output is finished.
///
/// A closed pipe (`fsdigest ... | head -1`) means the reader had enough, which
/// is not a failure, so it keeps the status the tree itself earned.
///
/// # Arguments
/// * `written` (`io::Result<()>`): the outcome of writing the output.
/// * `unreadable` (`bool`): whether some node could not be read.
///
/// # Returns
/// `u8`: 0, or 1 if `unreadable`; 2 if output failed for any reason but a closed pipe.
fn exit_status(written: io::Result<()>, unreadable: bool) -> u8 {
    match written {
        Ok(()) => u8::from(unreadable),
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => u8::from(unreadable),
        Err(_) => 2,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds an update with the given counts.
    ///
    /// # Arguments
    /// * `files` (`u64`): files done.
    /// * `bytes` (`u64`): bytes done.
    ///
    /// # Returns
    /// `ProgressUpdate`: out of 10 files and 1000 bytes.
    fn of(files: u64, bytes: u64) -> ProgressUpdate {
        ProgressUpdate::new(files, 10, bytes, 1000)
    }

    /// The first update is always written; later ones wait out the interval,
    /// except the final one; repeats and out-of-order counts are handled.
    #[test]
    fn progress_throttle_merge_and_final() {
        let mut state = ProgressState {
            last_ms: None,
            last: None,
        };
        assert_eq!(state.next(of(0, 10), 0), Some(of(0, 10)));
        assert_eq!(state.next(of(1, 20), 100), None);
        assert_eq!(state.next(of(2, 30), 250), Some(of(2, 30)));
        assert_eq!(state.next(of(1, 25), 600), None);
        assert_eq!(state.next(of(3, 40), 600), Some(of(3, 40)));
        assert_eq!(state.next(of(2, 50), 601), None);
        assert_eq!(state.next(of(2, 900), 900), Some(of(3, 900)));
        assert_eq!(state.next(of(10, 1000), 901), Some(of(10, 1000)));
        assert_eq!(state.next(of(10, 1000), 1500), None);
        assert_eq!(state.next(of(9, 1000), 2000), None);
    }

    /// An empty tree writes exactly one record, `0` of `0`.
    #[test]
    fn progress_with_nothing_to_do_writes_once() {
        let mut state = ProgressState {
            last_ms: None,
            last: None,
        };
        let none = ProgressUpdate::default();
        assert_eq!(state.next(none, 0), Some(none));
        assert_eq!(state.next(none, 5000), None);
    }

    /// Success is 0 or 1 by readability; a closed pipe changes nothing; any
    /// other write error is fatal.
    #[test]
    fn exit_statuses() {
        assert_eq!(exit_status(Ok(()), false), 0);
        assert_eq!(exit_status(Ok(()), true), 1);
        let pipe = || Err(io::Error::from(io::ErrorKind::BrokenPipe));
        assert_eq!(exit_status(pipe(), false), 0);
        assert_eq!(exit_status(pipe(), true), 1);
        assert_eq!(
            exit_status(Err(io::Error::from(io::ErrorKind::PermissionDenied)), false),
            2
        );
    }
}
