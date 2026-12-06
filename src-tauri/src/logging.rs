//! The app's log: `tracing` events to stderr and to a daily file in the app
//! log folder, filtered by `RUST_LOG`.
//!
//! The user's own words (search queries, headwords) are logged only at
//! `debug` and `trace`, which the default filter leaves out, so a log someone
//! sends in holds no lookups unless they turned those levels on.

use std::path::Path;
use std::sync::{Mutex, PoisonError};

use tracing_appender::non_blocking::WorkerGuard;
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, fmt};

/// Without `RUST_LOG` (or with one that doesn't parse): the app's own
/// events from `info` up, other crates' from `warn` up.
const DEFAULT_FILTER: &str = "ultra_dict_lib=info,warn";

/// Log files kept, one a day: `ultra-dict.YYYY-MM-DD.log`.
const MAX_LOG_FILES: usize = 7;

/// Keeps the log file written until [`LogGuard::finish`].
pub struct LogGuard {
    file: Mutex<Option<WorkerGuard>>,
}

impl LogGuard {
    /// Writes out what is still buffered and stops writing the file. Call
    /// as the app exits: its event loop ends the process without dropping
    /// the app's state.
    pub fn finish(&self) {
        self.file.lock().unwrap_or_else(PoisonError::into_inner).take();
    }
}

/// Starts logging to stderr and to a file in `dir`, and logs panics.
///
/// If the file can't be created, logs to stderr alone and says why. Does
/// nothing if logging was already started (by an earlier call or a test).
pub fn init(dir: &Path) -> LogGuard {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(DEFAULT_FILTER));
    let file = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix("ultra-dict")
        .filename_suffix("log")
        .max_log_files(MAX_LOG_FILES)
        .build(dir);
    let (file_layer, guard, file_error) = match file {
        Ok(file) => {
            let (writer, guard) = tracing_appender::non_blocking(file);
            (Some(fmt::layer().with_ansi(false).with_writer(writer)), Some(guard), None)
        }
        Err(e) => (None, None, Some(e)),
    };
    let started = tracing_subscriber::registry()
        .with(filter)
        .with(fmt::layer().with_writer(std::io::stderr))
        .with(file_layer)
        .try_init()
        .is_ok();
    if !started {
        return LogGuard { file: Mutex::new(None) };
    }
    if let Some(e) = file_error {
        tracing::warn!("cannot write the log file in {}: {e}", dir.display());
    }
    log_panics();
    LogGuard { file: Mutex::new(guard) }
}

/// Logs each panic before the default hook reports it: a release build on
/// Windows has no console to show it on.
fn log_panics() {
    let report = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!("{info}");
        report(info);
    }));
}
