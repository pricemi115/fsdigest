// SPDX-License-Identifier: MIT OR Apache-2.0

//! Turns Ctrl+C into a `Cancel` while a computation runs.
//!
//! On Unix, a SIGINT handler sets a flag, and a small watcher thread notices
//! the flag and cancels. The handler may only do things that are safe inside a
//! signal handler, so all it does is store to an atomic: it cannot call
//! `Cancel::cancel` directly, because that would reach through an `Arc`. Where
//! this is not implemented (Windows), Ctrl+C keeps its default effect and ends
//! the process at once. A process started with Ctrl+C ignored keeps ignoring it.

use fsdigest_core::Cancel;

#[cfg(unix)]
mod imp {
    use std::os::raw::c_int;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::thread;
    use std::time::Duration;

    use fsdigest_core::Cancel;

    const SIGINT: c_int = 2;
    const SIG_IGN: usize = 1;

    static INTERRUPTED: AtomicBool = AtomicBool::new(false);
    static STOP_WATCHING: AtomicBool = AtomicBool::new(false);
    static PREVIOUS: AtomicUsize = AtomicUsize::new(0);

    unsafe extern "C" {
        /// The C library's `signal`: installs a handler and returns the old one.
        fn signal(signum: c_int, handler: usize) -> usize;
    }

    /// The SIGINT handler: records that Ctrl+C was pressed.
    ///
    /// # Arguments
    /// * `_signal` (`c_int`): the signal number, unused.
    extern "C" fn on_interrupt(_signal: c_int) {
        INTERRUPTED.store(true, Ordering::Relaxed);
    }

    /// Starts watching for Ctrl+C.
    ///
    /// If the process was started with Ctrl+C ignored (as a shell does for a
    /// background job), that choice is kept: nothing is installed.
    ///
    /// # Arguments
    /// * `cancel` (`&Cancel`): the switch to trigger when Ctrl+C arrives.
    ///
    /// # Returns
    /// `()`: the handler and watcher are running; `stop` undoes them.
    pub fn start(cancel: &Cancel) {
        INTERRUPTED.store(false, Ordering::Relaxed);
        STOP_WATCHING.store(false, Ordering::Relaxed);
        let handler: extern "C" fn(c_int) = on_interrupt;
        // SAFETY: `signal` is the standard C function, the handler only stores
        // to an atomic, and both arguments are valid for the call.
        let previous = unsafe { signal(SIGINT, handler as usize) };
        if previous == SIG_IGN {
            // SAFETY: putting back the disposition the call above returned.
            unsafe {
                signal(SIGINT, SIG_IGN);
            }
            INTERRUPTED.store(false, Ordering::Relaxed);
            STOP_WATCHING.store(true, Ordering::Relaxed);
            return;
        }
        PREVIOUS.store(previous, Ordering::Relaxed);
        let cancel = cancel.clone();
        thread::spawn(move || {
            while !STOP_WATCHING.load(Ordering::Relaxed) {
                if INTERRUPTED.load(Ordering::Relaxed) {
                    cancel.cancel();
                    return;
                }
                thread::sleep(Duration::from_millis(20));
            }
        });
    }

    /// Stops watching and puts back whatever Ctrl+C did before `start`.
    ///
    /// # Returns
    /// `()`: Ctrl+C has its earlier effect again.
    pub fn stop() {
        if !STOP_WATCHING.swap(true, Ordering::Relaxed) {
            // SAFETY: restoring the disposition `start` saw, with the standard
            // C function.
            unsafe {
                signal(SIGINT, PREVIOUS.load(Ordering::Relaxed));
            }
        }
    }

    /// Tells whether Ctrl+C arrived since `start`.
    ///
    /// # Returns
    /// `bool`: `true` if it did.
    pub fn interrupted() -> bool {
        INTERRUPTED.load(Ordering::Relaxed)
    }
}

#[cfg(not(unix))]
mod imp {
    use fsdigest_core::Cancel;

    /// Does nothing on this platform.
    ///
    /// # Arguments
    /// * `_cancel` (`&Cancel`): unused.
    pub fn start(_cancel: &Cancel) {}

    /// Does nothing on this platform.
    pub fn stop() {}

    /// Ctrl+C is never seen on this platform.
    ///
    /// # Returns
    /// `bool`: always `false`.
    pub fn interrupted() -> bool {
        false
    }
}

/// Ctrl+C triggers the switch for as long as this value lives. Dropping it
/// restores what Ctrl+C did before, so output that follows can be interrupted
/// normally. Keep at most one alive at a time: the handler and its flags are
/// process-wide.
pub struct Watch(());

impl Watch {
    /// Starts watching for Ctrl+C.
    ///
    /// # Arguments
    /// * `cancel` (`&Cancel`): the switch to trigger.
    ///
    /// # Returns
    /// `Watch`: keep it alive for the duration of the computation.
    pub fn start(cancel: &Cancel) -> Watch {
        imp::start(cancel);
        Watch(())
    }
}

impl Watch {
    /// Stops watching, then tells whether Ctrl+C arrived while watching, even
    /// if the computation had already finished by then. Reading after the old
    /// behavior is back means no Ctrl+C can fall between the check and the stop.
    ///
    /// # Returns
    /// `bool`: `true` if Ctrl+C arrived.
    pub fn finish(self) -> bool {
        imp::stop();
        imp::interrupted()
    }
}

impl Drop for Watch {
    /// Stops watching.
    fn drop(&mut self) {
        imp::stop();
    }
}
