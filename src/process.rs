//! What runs in a pane's pseudo-terminal: the foreground process (the shell when it waits at
//! its prompt, the running program otherwise), its folder and its name. macOS only for now.

use std::os::fd::RawFd;
use std::path::PathBuf;

/// Programs that count as "the shell waiting": closing a pane that runs one needs no asking.
const SHELLS: &[&str] = &["zsh", "bash", "fish", "sh", "dash", "ksh", "tcsh", "csh", "nu", "login"];

/// The folder the pane's foreground process (usually the shell) is in.
#[cfg(target_os = "macos")]
pub fn foreground_cwd(pty_fd: RawFd) -> Option<PathBuf> {
    use std::ffi::CStr;
    use std::os::unix::ffi::OsStrExt;

    // SAFETY: plain system calls on a descriptor we own and a zeroed struct of the size we pass.
    unsafe {
        let pid = libc::tcgetpgrp(pty_fd);
        if pid <= 0 {
            return None;
        }
        let mut info: libc::proc_vnodepathinfo = std::mem::zeroed();
        let size = std::mem::size_of::<libc::proc_vnodepathinfo>() as libc::c_int;
        let read = libc::proc_pidinfo(pid, libc::PROC_PIDVNODEPATHINFO, 0, (&raw mut info).cast(), size);
        if read != size {
            return None;
        }
        let path = CStr::from_ptr(info.pvi_cdir.vip_path.as_ptr().cast());
        Some(PathBuf::from(std::ffi::OsStr::from_bytes(path.to_bytes())))
    }
}

#[cfg(not(target_os = "macos"))]
pub fn foreground_cwd(_pty_fd: RawFd) -> Option<PathBuf> {
    None
}

/// The process group in the foreground of the pane's terminal.
fn foreground(pty_fd: RawFd) -> Option<libc::pid_t> {
    // SAFETY: a plain system call on a descriptor we own.
    let pid = unsafe { libc::tcgetpgrp(pty_fd) };
    (pid > 0).then_some(pid)
}

/// The name of process `pid` (`vim`, `zsh`, …). None for processes of another user, such as
/// setuid programs (`top`, `sudo`): macOS doesn't tell.
#[cfg(target_os = "macos")]
fn name(pid: libc::pid_t) -> Option<String> {
    let mut buffer = [0u8; 256];
    // SAFETY: a buffer of the size we pass.
    let length = unsafe { libc::proc_name(pid, buffer.as_mut_ptr().cast(), buffer.len() as u32) };
    (length > 0).then(|| String::from_utf8_lossy(&buffer[..length as usize]).into_owned())
}

#[cfg(not(target_os = "macos"))]
fn name(_pid: libc::pid_t) -> Option<String> {
    None
}

/// The program running in the pane, if it isn't just the shell at its prompt. A program whose
/// name can't be read is still one: "a program".
pub fn running_program(pty_fd: RawFd) -> Option<String> {
    let pid = foreground(pty_fd)?;
    match name(pid) {
        Some(name) if SHELLS.contains(&name.trim_start_matches('-')) => None,
        Some(name) => Some(name),
        None => Some("a program".to_owned()),
    }
}
