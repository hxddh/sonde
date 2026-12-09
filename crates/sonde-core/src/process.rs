//! Ending a program sonde started with every process it started, on
//! Windows, where there is no process group to signal.

/// Ends the process `pid` and every process it started (`taskkill /T /F`,
/// from the system's own folder, not one `PATH` names first). Whether
/// taskkill said it did.
#[cfg(windows)]
pub fn end_tree(pid: u32) -> bool {
    use std::os::windows::process::CommandExt;
    // (no console window of its own flashed up from the app)
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let taskkill = std::env::var_os("SystemRoot")
        .map(|root| {
            std::path::PathBuf::from(root)
                .join("System32")
                .join("taskkill.exe")
        })
        .unwrap_or_else(|| "taskkill.exe".into());
    std::process::Command::new(taskkill)
        .args(["/T", "/F", "/PID", &pid.to_string()])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .is_ok_and(|s| s.success())
}
