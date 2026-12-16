//! Opening at login: a launch agent that starts the app with `--login`, so
//! it starts in the menu bar without its window. Its file is named after
//! this app, apart from the Tauri app's.

use super::LOGIN_ARG;
use auto_launch::{AutoLaunch, AutoLaunchBuilder, MacOSLaunchMode};

/// Names the launch agent's file.
const AGENT: &str = "ThingyNext";

fn agent() -> anyhow::Result<AutoLaunch> {
    let exe = std::env::current_exe()?;
    let path = exe
        .to_str()
        .ok_or_else(|| anyhow::anyhow!("the app's path is not UTF-8"))?;

    Ok(AutoLaunchBuilder::new()
        .set_app_name(AGENT)
        .set_app_path(path)
        .set_macos_launch_mode(MacOSLaunchMode::LaunchAgent)
        .set_args(&[LOGIN_ARG])
        .build()?)
}

/// Whether the app opens at login.
pub fn enabled() -> anyhow::Result<bool> {
    Ok(agent()?.is_enabled()?)
}

/// Opens the app at login, or stops.
pub fn set(open_at_login: bool) -> anyhow::Result<()> {
    let agent = agent()?;

    match open_at_login {
        true => agent.enable()?,
        false => agent.disable()?,
    }

    Ok(())
}

/// Writes an enabled agent again, so it names where the app is now after it
/// moved. A development build leaves it alone. It blocks.
pub(super) fn refresh() {
    if cfg!(debug_assertions) {
        return;
    }

    match enabled() {
        Ok(true) => {
            if let Err(e) = set(true) {
                log::warn!("refreshing the login item: {e:#}");
            }
        }
        Ok(false) => {}
        Err(e) => log::warn!("reading the login item: {e:#}"),
    }
}
