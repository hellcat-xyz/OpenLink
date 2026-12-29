//! Windows camera host process scoped to a single approved engine stream.
use std::process::Stdio;
use std::time::Duration;

use openlink_core::engine::screen::ViewerStream;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, Command};

fn host_path() -> Result<std::path::PathBuf, String> {
    // A production camera is a separately elevated component in Program Files.
    // Never load a privileged COM DLL from the per-user OpenLink install directory.
    let installed = std::env::var_os("ProgramW6432")
        .or_else(|| std::env::var_os("ProgramFiles"))
        .map(std::path::PathBuf::from)
        .map(|p| p.join("OpenLink Camera").join("OpenLinkCameraHost.exe"));
    if let Some(path) = installed.filter(|p| p.is_file()) {
        return Ok(path);
    }
    #[cfg(debug_assertions)]
    {
        let path = std::env::current_exe()
            .map_err(|e| e.to_string())?
            .with_file_name("OpenLinkCameraHost.exe");
        if path.is_file() {
            return Ok(path);
        }
    }
    Err("Install the optional OpenLink Camera component on Windows 11 to use it.".into())
}

/// Starts the current-user virtual camera with neutral output until consent arrives.
pub async fn launch(fps: u8) -> Result<Child, String> {
    let path = host_path()?;
    let mut cmd = Command::new(path);
    if fps == 60 {
        cmd.arg("--60fps");
    }
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| "Install the OpenLink Camera component on Windows 11 to use it.".to_owned())?;
    let mut output = child
        .stdout
        .take()
        .ok_or("Camera host output unavailable.")?;
    let mut ready = [0; 5];
    if !matches!(
        tokio::time::timeout(Duration::from_secs(12), output.read_exact(&mut ready)).await,
        Ok(Ok(_))
    ) || &ready != b"ready"
    {
        return Err("Windows could not start OpenLink Camera. Check its installation and camera privacy settings.".into());
    }
    Ok(child)
}

/// The engine cancellation token takes priority even during a blocked pipe write.
pub async fn deliver(mut child: Child, mut stream: ViewerStream) {
    let Some(mut input) = child.stdin.take() else {
        return;
    };
    let cancelled = stream.cancelled();
    let write = async {
        while let Some(packet) = stream.recv().await {
            let Ok(size) = u32::try_from(packet.0.len()) else {
                break;
            };
            let result = tokio::time::timeout(Duration::from_secs(2), async {
                input.write_all(&size.to_le_bytes()).await?;
                input.write_all(&packet.0).await
            })
            .await;
            if !matches!(result, Ok(Ok(()))) {
                break;
            }
        }
    };
    tokio::select! {
        biased;
        () = cancelled => (),
        _ = child.wait() => (),
        () = write => (),
    }
    drop(input);
    // Revoke the publishing process immediately. Session lifetime ties the OS
    // camera to its handle even if the decoder or consumer stops responding.
    let _ = child.kill().await;
}
