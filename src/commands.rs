//! The commands of the command list (double-press ⌘). Each one acts on the folder the shell in
//! the focused pane is in. Add a command by adding an entry to [`COMMANDS`].

use std::path::{Path, PathBuf};
use std::process::Command as Process;

pub struct Command {
    pub name: &'static str,
    /// What it does, shown next to its name. `args` is a hint for what can follow the name.
    pub description: &'static str,
    pub args: &'static str,
    /// Runs the command with what was typed after its name. An error is shown in the list.
    pub run: fn(&Context, &str) -> Result<(), String>,
}

/// What a command knows about where it was called from.
pub struct Context {
    /// The shell's current folder.
    pub cwd: PathBuf,
}

pub const COMMANDS: &[Command] = &[
    Command { name: "editor", description: "Open this folder in RustyText", args: "[file]", run: editor },
    Command { name: "github", description: "Open this repository on GitHub", args: "[pulls|issues|actions]", run: github },
];

/// `editor`: this folder, or the file named after the command, in RustyText.
fn editor(context: &Context, args: &str) -> Result<(), String> {
    let path = resolve(&context.cwd, args);
    if !path.exists() {
        return Err(format!("{} doesn't exist", path.display()));
    }
    run(Process::new("open").arg("-a").arg("RustyText").arg(&path)).map_err(|e| format!("Couldn't open RustyText: {e}"))
}

/// `github`: the repository's page on GitHub, on the current branch; `github pulls` and the like
/// open that page of the repository instead.
fn github(context: &Context, args: &str) -> Result<(), String> {
    let url = github_page(context, args)?;
    run(Process::new("open").arg(&url)).map_err(|e| format!("Couldn't open {url}: {e}"))
}

/// The address `github` opens.
fn github_page(context: &Context, args: &str) -> Result<String, String> {
    let git = |args: &[&str]| -> Option<String> {
        let output = Process::new("git").arg("-C").arg(&context.cwd).args(args).output().ok()?;
        output.status.success().then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
    };
    if git(&["rev-parse", "--git-dir"]).is_none() {
        return Err(format!("{} isn't in a git repository", context.cwd.display()));
    }
    let remote = git(&["remote", "get-url", "origin"]).ok_or("This repository has no `origin` remote")?;
    let mut url = github_url(&remote).ok_or_else(|| format!("`origin` isn't on GitHub: {remote}"))?;
    let page = args.trim().trim_matches('/');
    if !page.is_empty() {
        url = format!("{url}/{page}");
    } else if let Some(branch) = git(&["rev-parse", "--abbrev-ref", "HEAD"]).filter(|b| b != "HEAD") {
        url = format!("{url}/tree/{branch}");
    }
    Ok(url)
}

/// The web address of a GitHub remote, from its SSH or HTTPS form.
fn github_url(remote: &str) -> Option<String> {
    let path = remote
        .strip_prefix("git@github.com:")
        .or_else(|| remote.strip_prefix("ssh://git@github.com/"))
        .or_else(|| remote.strip_prefix("https://github.com/"))
        .or_else(|| remote.strip_prefix("http://github.com/"))?;
    let path = path.trim_end_matches('/').trim_end_matches(".git");
    (path.split('/').filter(|part| !part.is_empty()).count() == 2).then(|| format!("https://github.com/{path}"))
}

/// `arg` as a path: relative to `cwd`, `~` for home, or `cwd` itself when empty.
fn resolve(cwd: &Path, arg: &str) -> PathBuf {
    let arg = arg.trim();
    if arg.is_empty() {
        cwd.to_path_buf()
    } else if let Some(rest) = arg.strip_prefix("~/").or(if arg == "~" { Some("") } else { None }) {
        std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default().join(rest)
    } else {
        cwd.join(arg)
    }
}

fn run(process: &mut Process) -> Result<(), String> {
    let output = process.output().map_err(|e| e.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}

/// The commands matching what was typed: names starting with it first, then names containing
/// its letters in order. Only the part before the first space counts; the rest is arguments.
pub fn matching(query: &str) -> Vec<&'static Command> {
    let name = query.trim_start().trim_start_matches('/').split(' ').next().unwrap_or("").to_lowercase();
    let typed_args = query.trim_start().contains(' ');
    let in_order = |candidate: &str| {
        let mut letters = candidate.chars();
        name.chars().all(|c| letters.any(|l| l == c))
    };
    let mut found: Vec<&Command> = COMMANDS.iter().filter(|c| c.name.starts_with(&name)).collect();
    if !typed_args {
        found.extend(COMMANDS.iter().filter(|c| !c.name.starts_with(&name) && in_order(c.name)));
    }
    found
}

/// What follows the command's name in `query`.
pub fn arguments(query: &str) -> &str {
    query.trim_start().split_once(' ').map_or("", |(_, rest)| rest.trim())
}

/// The folder the pane's foreground process (usually the shell) is in.
#[cfg(target_os = "macos")]
pub fn foreground_cwd(pty_fd: std::os::fd::RawFd) -> Option<PathBuf> {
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
pub fn foreground_cwd(_pty_fd: std::os::fd::RawFd) -> Option<PathBuf> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turns_remotes_into_github_pages() {
        let page = Some("https://github.com/owner/repo".to_owned());
        assert_eq!(github_url("git@github.com:owner/repo.git"), page);
        assert_eq!(github_url("https://github.com/owner/repo.git"), page);
        assert_eq!(github_url("https://github.com/owner/repo"), page);
        assert_eq!(github_url("ssh://git@github.com/owner/repo.git"), page);
        assert_eq!(github_url("git@gitlab.com:owner/repo.git"), None);
    }

    #[test]
    fn filters_commands_like_claude_code() {
        let names = |q: &str| matching(q).iter().map(|c| c.name).collect::<Vec<_>>();
        assert_eq!(names(""), ["editor", "github"]);
        assert_eq!(names("ed"), ["editor"]);
        assert_eq!(names("/gi"), ["github"]);
        assert_eq!(names("gh"), ["github"]); // letters in order
        assert_eq!(names("github pulls"), ["github"]);
        assert_eq!(names("e notes.md"), ["editor"]);
        assert!(names("zz").is_empty());
        assert_eq!(arguments("github pulls"), "pulls");
        assert_eq!(arguments("editor"), "");
    }

    #[test]
    fn finds_the_page_of_a_real_repository() {
        // This project's own folder: a repository, possibly without a GitHub remote yet.
        let context = Context { cwd: PathBuf::from(env!("CARGO_MANIFEST_DIR")) };
        match github_page(&context, "") {
            Ok(url) => assert!(url.starts_with("https://github.com/")),
            Err(error) => assert!(error.contains("origin"), "{error}"),
        }
        let outside = Context { cwd: PathBuf::from("/") };
        assert!(github_page(&outside, "").unwrap_err().contains("isn't in a git repository"));
    }

    #[test]
    fn resolves_paths_from_the_shell_folder() {
        let cwd = Path::new("/work/project");
        assert_eq!(resolve(cwd, ""), PathBuf::from("/work/project"));
        assert_eq!(resolve(cwd, "src/main.rs"), PathBuf::from("/work/project/src/main.rs"));
        assert_eq!(resolve(cwd, "/etc/hosts"), PathBuf::from("/etc/hosts"));
    }
}
