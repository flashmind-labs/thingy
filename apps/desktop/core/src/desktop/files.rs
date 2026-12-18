//! A file on this computer the assistant sends the user, for `Request::ReadFile`.

use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};
use thingy_proto::desktop::{MAX_READ_FILE, MacFile, Reply};

/// Reads the file at `path`, with a leading `~` as the home folder.
pub fn read(path: &Path) -> Reply {
    match read_at(&expand(path, dirs::home_dir().as_deref())) {
        Ok(file) => Reply::File(file),
        Err(reason) => Reply::Failed {
            reason,
            missing: None,
        },
    }
}

/// `path` with a leading `~` replaced by `home`.
fn expand(path: &Path, home: Option<&Path>) -> PathBuf {
    match (path.strip_prefix("~"), home) {
        (Ok(rest), Some(home)) => home.join(rest),
        _ => path.to_owned(),
    }
}

fn read_at(path: &Path) -> Result<MacFile, String> {
    let shown = path.display();

    if !path.is_absolute() {
        return Err(format!("{shown} is not a full path on the Mac."));
    }

    let meta = fs::metadata(path).map_err(|e| format!("Cannot read {shown} on the Mac: {e}."))?;

    if !meta.is_file() {
        return Err(format!("{shown} on the Mac is not a file."));
    }

    let too_large = || format!("{shown} is larger than {} MiB.", MAX_READ_FILE >> 20);

    if meta.len() > MAX_READ_FILE {
        return Err(too_large());
    }

    // The file may grow after the check, so the read stops past the cap too.
    let mut data = Vec::new();
    fs::File::open(path)
        .and_then(|file| file.take(MAX_READ_FILE + 1).read_to_end(&mut data))
        .map_err(|e| format!("Cannot read {shown} on the Mac: {e}."))?;

    if data.len() as u64 > MAX_READ_FILE {
        return Err(too_large());
    }

    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok(MacFile { name, data })
}

#[cfg(test)]
#[path = "../tests/desktop_files.rs"]
mod tests;
