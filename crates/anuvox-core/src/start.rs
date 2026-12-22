//! Starting the programs Anuvox works with.

use std::{ffi::OsStr, process::Command};

/// A program to start. On Windows a window without a console would open one for each of them,
/// for a moment and in front of the film; this keeps it away.
pub fn program(name: impl AsRef<OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new(name);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c
}
