//! Homebrew on this computer, for `Request::BrewSearch` and
//! `Request::BrewInstall`. A GUI app starts with a bare `PATH`, so brew is
//! looked for where its installer puts it. Names come as `BrewName`, which
//! cannot start with `-`, and go to brew as separate arguments, never
//! through a shell. Every call blocks.

use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use thingy_proto::desktop::{BrewName, Reply};

/// Where Homebrew's installer puts brew: Apple silicon, then Intel.
const BREW_PATHS: [&str; 2] = ["/opt/homebrew/bin/brew", "/usr/local/bin/brew"];
/// The most of brew's output a reply carries, from its end.
const MAX_OUTPUT: usize = 6000;

/// Searches Homebrew for `query`, without updating brew first.
pub(crate) fn search(query: &BrewName) -> Reply {
    run(
        &["search", query.as_ref()],
        &[("HOMEBREW_NO_AUTO_UPDATE", "1")],
    )
}

/// Installs the formula `name`, or the cask when `cask`.
pub(crate) fn install(name: &BrewName, cask: bool) -> Reply {
    let kind = if cask { "--cask" } else { "--formula" };
    run(&["install", kind, name.as_ref()], &[])
}

/// Runs brew with `args`, and `env` on top of what it always gets.
fn run(args: &[&str], env: &[(&str, &str)]) -> Reply {
    let Some(brew) = find_brew(BREW_PATHS.iter().map(Path::new)) else {
        return failed(
            "Homebrew is not installed on this Mac. It installs from https://brew.sh.".to_owned(),
        );
    };
    // brew finds its own tools next to it; the rest of PATH is the system's.
    let bin = brew.parent().unwrap_or(Path::new("/usr/local/bin"));
    let path = format!("{}:/usr/bin:/bin:/usr/sbin:/sbin", bin.display());
    let output = Command::new(&brew)
        .args(args)
        .env("PATH", path)
        .env("NONINTERACTIVE", "1")
        .env("HOMEBREW_NO_ENV_HINTS", "1")
        .env("HOMEBREW_NO_COLOR", "1")
        .envs(env.iter().copied())
        .stdin(Stdio::null())
        .output();

    match output {
        Ok(output) => {
            let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
            let errors = String::from_utf8_lossy(&output.stderr);

            if !errors.trim().is_empty() {
                text.push('\n');
                text.push_str(&errors);
            }

            let text = tail(text.trim(), MAX_OUTPUT);

            match output.status.success() {
                true => Reply::Done { detail: text },
                false => failed(format!(
                    "brew {} failed ({}):\n{text}",
                    args[0], output.status
                )),
            }
        }
        Err(e) => failed(format!("brew could not run: {e}")),
    }
}

/// The first of `paths` that is a file.
fn find_brew<'a>(mut paths: impl Iterator<Item = &'a Path>) -> Option<PathBuf> {
    paths.find(|path| path.is_file()).map(Path::to_path_buf)
}

/// The last `max` bytes of `text` or less, cut at a character.
pub(super) fn tail(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }

    let mut start = text.len() - max;

    while !text.is_char_boundary(start) {
        start += 1;
    }

    format!("...{}", &text[start..])
}

fn failed(reason: String) -> Reply {
    Reply::Failed {
        reason,
        missing: None,
    }
}

#[cfg(test)]
#[path = "../tests/desktop_brew.rs"]
mod tests;
