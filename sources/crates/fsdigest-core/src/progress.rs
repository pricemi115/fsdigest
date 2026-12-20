// SPDX-License-Identifier: MIT OR Apache-2.0

//! Progress reporting and cancellation for a running computation.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// A cancellation switch shared between the code that starts a computation and
/// the code that may want to stop it.
///
/// Cloning gives another handle to the same switch, the way copying a
/// reference to a Swift class instance does. Any handle can cancel; every
/// handle sees it. It is safe to use from any thread.
#[derive(Clone, Debug, Default)]
pub struct Cancel {
    flag: Arc<AtomicBool>,
}

impl Cancel {
    /// Creates a switch that is not cancelled.
    ///
    /// # Returns
    /// `Cancel`: a new, independent switch.
    pub fn new() -> Cancel {
        Cancel::default()
    }

    /// Asks the computation to stop. It stops at its next read, not at once.
    /// Cancelling twice, or after the computation finished, does nothing more.
    pub fn cancel(&self) {
        self.flag.store(true, Ordering::Relaxed);
    }

    /// Tells whether `cancel` has been called on any handle.
    ///
    /// # Returns
    /// `bool`: `true` once cancelled.
    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::Relaxed)
    }
}

/// A snapshot of how far a computation has got.
///
/// The totals count the readable files found when the tree was built.
/// `files_done` counts files finished, whether or not they could be read, and
/// `bytes_done` counts bytes actually read, so after a failure or a file that
/// changed size the two `done` values may not reach their totals.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ProgressUpdate {
    /// Files finished so far.
    pub files_done: u64,
    /// Files that will be read in all.
    pub files_total: u64,
    /// Bytes read so far.
    pub bytes_done: u64,
    /// Bytes in all the files that will be read.
    pub bytes_total: u64,
}

impl ProgressUpdate {
    /// Creates a snapshot.
    ///
    /// # Arguments
    /// * `files_done` (`u64`): files finished.
    /// * `files_total` (`u64`): files to read in all.
    /// * `bytes_done` (`u64`): bytes read.
    /// * `bytes_total` (`u64`): bytes to read in all.
    ///
    /// # Returns
    /// `ProgressUpdate`: the snapshot.
    pub fn new(
        files_done: u64,
        files_total: u64,
        bytes_done: u64,
        bytes_total: u64,
    ) -> ProgressUpdate {
        ProgressUpdate {
            files_done,
            files_total,
            bytes_done,
            bytes_total,
        }
    }
}

/// Receives progress while digests are computed.
///
/// `update` is called from the worker threads, often and at any moment, so it
/// must be quick and must not block. Calls from different threads can arrive
/// slightly out of order, so a consumer that prints a number should keep the
/// largest it has seen. A last update with the final counts is sent when the
/// computation finishes. This is the Rust counterpart of a `@Sendable`
/// closure: the `Send + Sync` bounds are what allow many threads to share it.
pub trait Progress: Send + Sync {
    /// Called with the latest counts.
    ///
    /// # Arguments
    /// * `update` (`ProgressUpdate`): the counts at the moment of the call.
    fn update(&self, update: ProgressUpdate);
}

/// A `Progress` that ignores everything, for callers that do not want updates.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoProgress;

impl Progress for NoProgress {
    /// Ignores the update.
    ///
    /// # Arguments
    /// * `_update` (`ProgressUpdate`): unused.
    fn update(&self, _update: ProgressUpdate) {}
}

/// Any thread-safe closure taking a `ProgressUpdate` can be passed as progress.
impl<F: Fn(ProgressUpdate) + Send + Sync> Progress for F {
    /// Passes the update to the closure.
    ///
    /// # Arguments
    /// * `update` (`ProgressUpdate`): the counts to pass on.
    fn update(&self, update: ProgressUpdate) {
        self(update)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A switch starts clear, and cancelling through one handle shows on all.
    #[test]
    fn cancel_is_shared_between_clones() {
        let cancel = Cancel::new();
        let other = cancel.clone();
        assert!(!cancel.is_cancelled() && !other.is_cancelled());
        other.cancel();
        other.cancel();
        assert!(cancel.is_cancelled());
        assert!(!Cancel::new().is_cancelled());
    }

    /// A closure works as progress.
    #[test]
    fn closures_are_progress() {
        use std::sync::Mutex;
        let seen = Mutex::new(Vec::new());
        let progress = |update: ProgressUpdate| seen.lock().unwrap().push(update.files_done);
        let as_trait: &dyn Progress = &progress;
        as_trait.update(ProgressUpdate::new(3, 4, 0, 0));
        assert_eq!(*seen.lock().unwrap(), [3]);
        NoProgress.update(ProgressUpdate::default());
    }
}
