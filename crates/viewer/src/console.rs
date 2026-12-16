//! Windows: what is printed, though the executable is one of windows and not of a console.
//!
//! Started from Explorer, it would otherwise open a console beside its window. Started from a
//! console, it is not given that one, so `--help`, `--licenses` and errors would go nowhere.

/// Print to the console this was started from, if it was, and what is printed is not sent to
/// a file or a pipe. To be called before anything is printed.
#[cfg(windows)]
pub fn attach() {
    use std::os::windows::io::IntoRawHandle;
    use windows_sys::Win32::System::Console::{
        AttachConsole, GetStdHandle, SetStdHandle, ATTACH_PARENT_PROCESS, STD_ERROR_HANDLE,
        STD_OUTPUT_HANDLE,
    };
    // SAFETY: these take and return numbers and handles only. The handles that are set are
    // of files that are opened here and never closed.
    unsafe {
        let nowhere = |which| {
            let handle = GetStdHandle(which);
            handle.is_null() || handle as isize == -1
        };
        let missing = [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE].map(|which| (which, nowhere(which)));
        if !missing.iter().any(|(_, gone)| *gone) || AttachConsole(ATTACH_PARENT_PROCESS) == 0 {
            return;
        }
        for (which, gone) in missing {
            if gone {
                if let Ok(out) = std::fs::OpenOptions::new().write(true).open("CONOUT$") {
                    SetStdHandle(which, out.into_raw_handle());
                }
            }
        }
    }
}

#[cfg(not(windows))]
pub fn attach() {}
