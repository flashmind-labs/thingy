use super::*;
use std::io;

fn tauri_error() -> tauri::Error {
    tauri::Error::Io(io::Error::new(io::ErrorKind::NotFound, "no such window"))
}

#[test]
fn a_tauri_error_reads_as_it_did_before_command_error() {
    let before = DesktopError::Other(tauri_error().into()).to_string();

    assert_eq!(CommandError::from(tauri_error()).to_string(), before);
    assert_eq!(
        serde_json::to_value(CommandError::from(tauri_error())).ok(),
        Some(serde_json::Value::String(before))
    );
}

#[test]
fn a_core_error_keeps_its_text() {
    let error = CommandError::from(DesktopError::BadRequest("bad file".into()));

    assert_eq!(error.to_string(), "bad file");
}
