use std::ffi::OsStr;
use std::process::Command;

/// Windows process creation flag suppressing console window creation (`CREATE_NO_WINDOW`).
#[cfg(windows)]
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Constructs a `std::process::Command` that never flashes a console window on Windows.
pub fn hidden_std_command<S: AsRef<OsStr>>(program: S) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = &mut cmd;
    cmd
}
