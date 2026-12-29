//! The start with Windows (rule 6): one entry in the Windows registry, only for the Windows user this app runs as. An
//! entry for the whole PC would start a second copy, with its own empty data folder, for everybody who signs in.

use auto_launch::{AutoLaunch, AutoLaunchBuilder, WindowsEnableMode};

use crate::state::DATA_FOLDER;

pub fn is_on() -> Result<bool, String> {
    entry()?.is_enabled().map_err(|e| e.to_string())
}

/// Reads the entry again afterwards, because one that somebody made for the whole PC stays without a word.
pub fn set(on: bool) -> Result<(), String> {
    let entry = entry()?;
    if on { entry.enable() } else { entry.disable() }.map_err(|e| e.to_string())?;
    match (is_on()?, on) {
        (true, false) => {
            Err("another start with Windows is set for all users of this PC, and only its admin can remove it"
                .to_owned())
        }
        (false, true) => Err("it stays off, so somebody has turned it off for all users of this PC".to_owned()),
        _ => Ok(()),
    }
}

fn entry() -> Result<AutoLaunch, String> {
    let program = std::env::current_exe().map_err(|e| e.to_string())?;
    AutoLaunchBuilder::new()
        .set_app_name(DATA_FOLDER)
        .set_app_path(&program.to_string_lossy())
        .set_windows_enable_mode(WindowsEnableMode::CurrentUser)
        .build()
        .map_err(|e| e.to_string())
}
