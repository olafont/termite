//! What Termite leaves behind to explain how it ended.
//!
//! - The crash log: when Termite panics, what went wrong and where is written to
//!   `~/Library/Logs/Termite/crash-<date>.log`, as well as to stderr as usual. A panic on
//!   another thread (a pane's reader) is logged too, even if Termite goes on.
//! - The activity log, `termite.log` in the same folder: one line per launch, restore, close
//!   and quit, with the reason, and a line when a signal ends Termite.

use std::backtrace::Backtrace;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// Where crash logs go: `TERMITE_LOGS` if set (for tests), else `~/Library/Logs/Termite`.
pub fn folder() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("TERMITE_LOGS") {
        return Some(path.into());
    }
    Some(PathBuf::from(std::env::var_os("HOME")?).join("Library/Logs/Termite"))
}

/// Logs every panic from now on, then lets the default handler print it as before.
pub fn install() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "(no message)".to_owned());
        let location = info.location().map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column())).unwrap_or_default();
        let thread = std::thread::current().name().unwrap_or("unnamed").to_owned();
        let report = report(&message, &location, &thread, &Backtrace::force_capture().to_string());
        note(&format!("crashed: {message} (at {location}, thread {thread})"));
        if let Some(folder) = folder() {
            match write(&folder, &report) {
                Ok(path) => eprintln!("termite: crash log written to {}", path.display()),
                Err(error) => eprintln!("termite: couldn't write the crash log: {error}"),
            }
        }
        default(info);
    }));
}

/// The activity log, and the one before it once it grows past `LOG_LIMIT`.
const LOG: &str = "termite.log";
const OLD_LOG: &str = "termite.old.log";
const LOG_LIMIT: u64 = 512 * 1024;

/// Adds a line to the activity log.
pub fn note(message: &str) {
    let Some(folder) = folder() else { return };
    let path = folder.join(LOG);
    let write = || -> std::io::Result<()> {
        std::fs::create_dir_all(&folder)?;
        if std::fs::metadata(&path).is_ok_and(|m| m.len() > LOG_LIMIT) {
            std::fs::rename(&path, folder.join(OLD_LOG))?;
        }
        let mut file = std::fs::OpenOptions::new().create(true).append(true).open(&path)?;
        use std::io::Write as _;
        writeln!(file, "{} [{}] {message}", now("%Y-%m-%d %H:%M:%S"), std::process::id())
    };
    if let Err(error) = write() {
        eprintln!("termite: couldn't write to {}: {error}", path.display());
    }
}

/// The activity log, open for the signal handler (which may not allocate or lock).
static LOG_FD: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

/// Logs the signals that end Termite (SIGTERM from `kill` or a logout, SIGHUP, SIGINT,
/// SIGQUIT), then lets each do what it normally does. SIGKILL can't be caught.
pub fn log_signals() {
    let Some(path) = folder().map(|folder| folder.join(LOG)) else { return };
    let _ = std::fs::create_dir_all(path.parent().unwrap_or(&path));
    let Ok(path) = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()) else { return };
    // SAFETY: open, signal: plain system calls; the handler only uses async-signal-safe ones.
    unsafe {
        let fd = libc::open(path.as_ptr(), libc::O_WRONLY | libc::O_APPEND | libc::O_CREAT | libc::O_CLOEXEC, 0o644);
        if fd < 0 {
            return;
        }
        LOG_FD.store(fd, std::sync::atomic::Ordering::Relaxed);
        for signal in [libc::SIGTERM, libc::SIGHUP, libc::SIGINT, libc::SIGQUIT] {
            libc::signal(signal, on_signal as *const () as libc::sighandler_t);
        }
    }
}

extern "C" fn on_signal(signal: libc::c_int) {
    let message: &[u8] = match signal {
        libc::SIGTERM => b"Termite received SIGTERM and stops (session as last saved)\n",
        libc::SIGHUP => b"Termite received SIGHUP and stops (session as last saved)\n",
        libc::SIGINT => b"Termite received SIGINT and stops (session as last saved)\n",
        _ => b"Termite received SIGQUIT and stops (session as last saved)\n",
    };
    // SAFETY: write, signal and raise are async-signal-safe.
    unsafe {
        let fd = LOG_FD.load(std::sync::atomic::Ordering::Relaxed);
        if fd >= 0 {
            libc::write(fd, message.as_ptr().cast(), message.len());
        }
        libc::signal(signal, libc::SIG_DFL);
        libc::raise(signal);
    }
}

/// The text of a crash log.
fn report(message: &str, location: &str, thread: &str, backtrace: &str) -> String {
    let mut text = String::new();
    let _ = writeln!(text, "Termite {} crashed at {}", env!("CARGO_PKG_VERSION"), now("%Y-%m-%d %H:%M:%S"));
    let _ = writeln!(text, "macOS {}", macos_version());
    let _ = writeln!(text, "Thread: {thread}");
    let _ = writeln!(text, "Where: {location}");
    let _ = writeln!(text, "What: {message}");
    let _ = writeln!(text, "\nBacktrace:\n{backtrace}");
    text
}

/// Writes `report` to a new file in `folder`, named after the time.
fn write(folder: &Path, report: &str) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(folder)?;
    let path = folder.join(format!("crash-{}-{}.log", now("%Y-%m-%d-%H%M%S"), std::process::id()));
    std::fs::write(&path, report)?;
    Ok(path)
}

/// The local time, in strftime's `format`.
fn now(format: &str) -> String {
    let format = std::ffi::CString::new(format).unwrap_or_default();
    let mut buffer = [0u8; 64];
    // SAFETY: time, localtime_r and strftime write only into the structures and the buffer
    // given, whose sizes we pass.
    let length = unsafe {
        let time = libc::time(std::ptr::null_mut());
        let mut local: libc::tm = std::mem::zeroed();
        libc::localtime_r(&time, &mut local);
        libc::strftime(buffer.as_mut_ptr().cast(), buffer.len(), format.as_ptr(), &local)
    };
    String::from_utf8_lossy(&buffer[..length]).into_owned()
}

fn macos_version() -> String {
    std::process::Command::new("sw_vers")
        .arg("-productVersion")
        .output()
        .ok()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .unwrap_or_else(|| "unknown".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_a_crash_log() {
        let folder = std::env::temp_dir().join(format!("termite-logs-{}", std::process::id()));
        let report = report("index out of bounds", "src/pane.rs:12:5", "main", "0: termite::main");
        let path = write(&folder, &report).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("Where: src/pane.rs:12:5"));
        assert!(text.contains("What: index out of bounds"));
        assert!(text.contains("Backtrace:\n0: termite::main"));
        assert!(path.file_name().unwrap().to_string_lossy().starts_with("crash-20"));
        let _ = std::fs::remove_dir_all(folder);
    }
}
