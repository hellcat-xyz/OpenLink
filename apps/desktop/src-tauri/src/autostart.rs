//! Opt-in launch at Windows sign-in through the current user's `Run` registry key, the
//! unprivileged mechanism Windows itself lists under Settings > Apps > Startup. The value starts
//! this executable with `--minimized`. Changed with `reg.exe` (no shell, arguments passed
//! separately), so no extra dependency or unsafe FFI is needed.

use std::os::windows::process::CommandExt;
use std::process::Command;

const KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE: &str = "OpenLink";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn reg(args: &[&str]) -> std::io::Result<std::process::Output> {
    Command::new("reg.exe")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
}

fn command_line() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    Ok(format!("\"{}\" --minimized", exe.display()))
}

fn enabled() -> bool {
    let Ok(output) = reg(&["query", KEY, "/v", VALUE]) else {
        return false;
    };
    // An entry for another copy (e.g. a development build) does not count as this one.
    output.status.success()
        && command_line().is_ok_and(|line| {
            String::from_utf8_lossy(&output.stdout)
                .to_lowercase()
                .contains(&line.to_lowercase())
        })
}

/// Whether OpenLink starts at sign-in.
#[tauri::command]
pub async fn get_launch_at_login() -> bool {
    tokio::task::spawn_blocking(enabled).await.unwrap_or(false)
}

/// Turns launch at sign-in on or off and returns the resulting state.
#[tauri::command]
pub async fn set_launch_at_login(enabled: bool) -> Result<bool, String> {
    tokio::task::spawn_blocking(move || {
        let output = if enabled {
            let line = command_line()?;
            reg(&["add", KEY, "/v", VALUE, "/t", "REG_SZ", "/d", &line, "/f"])
        } else {
            reg(&["delete", KEY, "/v", VALUE, "/f"])
        }
        .map_err(|e| e.to_string())?;
        // Deleting a missing value fails; the result is checked by reading the key again.
        if enabled && !output.status.success() {
            return Err("Windows did not accept the startup entry.".to_owned());
        }
        Ok(self::enabled())
    })
    .await
    .map_err(|e| e.to_string())?
}
