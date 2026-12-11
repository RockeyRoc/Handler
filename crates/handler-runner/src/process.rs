use std::ffi::OsStr;

use tokio::process::Command;

pub use handler_core::hidden_std_command;

/// Constructs a `tokio::process::Command` that suppresses console windows (`CREATE_NO_WINDOW`) on Windows.
pub fn hidden_command<S: AsRef<OsStr>>(program: S) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        cmd.creation_flags(handler_core::process::CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = &mut cmd;
    cmd
}
