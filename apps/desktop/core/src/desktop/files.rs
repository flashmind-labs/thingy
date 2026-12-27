//! Files on this computer: one the assistant sends the user, for
//! `Request::ReadFile`, and one it saves here, for `Request::SaveFile`.

use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use thingy_proto::desktop::{MAX_READ_FILE, MAX_SAVE_FILE, MacFile, Reply, SavedFile};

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

/// Saves `data` as the file at `path`, with a leading `~` as the home
/// folder, creating missing folders; an existing file only when `overwrite`.
pub fn save(path: &Path, data: &[u8], overwrite: bool) -> Reply {
    match save_at(&expand(path, dirs::home_dir().as_deref()), data, overwrite) {
        Ok(saved) => Reply::Saved(saved),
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

/// Where the command runs: `cwd` with a leading `~` read as `home`, else
/// `home`. It must be a folder that exists.
pub(super) fn folder(cwd: Option<&Path>, home: Option<&Path>) -> Result<PathBuf, String> {
    let home_or = |rest: &Path| match home {
        Some(home) => Ok(home.join(rest)),
        None => Err("This computer has no home folder to run the command in.".to_owned()),
    };
    let dir = match cwd {
        None => home_or(Path::new(""))?,
        Some(cwd) => match cwd.strip_prefix("~") {
            Ok(rest) => home_or(rest)?,
            Err(_) => cwd.to_path_buf(),
        },
    };

    match dir.is_dir() {
        true => Ok(dir),
        false => Err(format!("{} is not a folder on this Mac.", dir.display())),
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

fn save_at(path: &Path, data: &[u8], overwrite: bool) -> Result<SavedFile, String> {
    let shown = path.display();

    if !path.is_absolute() {
        return Err(format!("{shown} is not a full path on the Mac."));
    }

    if data.len() as u64 > MAX_SAVE_FILE {
        return Err(format!(
            "The file is larger than {} MiB.",
            MAX_SAVE_FILE >> 20
        ));
    }

    if path.is_dir() {
        return Err(format!(
            "{shown} on the Mac is a folder: give the file's name at its end."
        ));
    }

    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).map_err(|e| {
            format!(
                "Cannot make the folder {} on the Mac: {e}.",
                folder.display()
            )
        })?;
    }

    // Opening with `create_new` refuses an existing file in the same step
    // that creates it, so nothing written in between is replaced.
    let mut options = fs::OpenOptions::new();
    options.write(true);
    match overwrite {
        true => options.create(true).truncate(true),
        false => options.create_new(true),
    };
    let mut file = options.open(path).map_err(|e| match e.kind() {
        io::ErrorKind::AlreadyExists => format!(
            "{shown} already exists on the Mac and was left as it is. Save it under another \
             name, or replace it with overwrite only if the user asked to."
        ),
        _ => format!("Cannot save {shown} on the Mac: {e}."),
    })?;
    if let Err(e) = file.write_all(data).and_then(|()| file.sync_all()) {
        // A new file left half written is removed; a replaced one is already lost.
        if !overwrite {
            let _ = fs::remove_file(path);
        }
        return Err(format!("Cannot save {shown} on the Mac: {e}."));
    }

    Ok(SavedFile {
        path: path.to_owned(),
        size: data.len() as u64,
    })
}

#[cfg(test)]
#[path = "../tests/desktop_files.rs"]
mod tests;
