//! Version-only console handling; ordinary GUI startup never attaches a console.
use std::io::{self, Write};

pub fn write(description: &str) -> io::Result<()> {
    #[cfg(windows)]
    prepare_stdout()?;
    writeln!(io::stdout().lock(), "{description}")
}

#[cfg(windows)]
fn prepare_stdout() -> io::Result<()> {
    use std::ffi::c_void;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetStdHandle(kind: u32) -> *mut c_void;
        fn AttachConsole(process_id: u32) -> i32;
    }
    const STD_OUTPUT_HANDLE: u32 = -11_i32 as u32;
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
    let usable = |handle: *mut c_void| !handle.is_null() && handle as isize != -1;

    // SAFETY: documented constant arguments; no returned pointer is dereferenced.
    unsafe {
        // Preserve existing console, file, pipe and NUL handles. Attaching can
        // replace standard handles, so redirected output must bypass it entirely.
        if usable(GetStdHandle(STD_OUTPUT_HANDLE)) {
            return Ok(());
        }
        if AttachConsole(ATTACH_PARENT_PROCESS) == 0 {
            return Err(io::Error::last_os_error());
        }
        // STARTF_USESTDHANDLES can leave stdout absent even after attachment.
        if !usable(GetStdHandle(STD_OUTPUT_HANDLE)) {
            return Err(io::Error::new(
                io::ErrorKind::NotConnected,
                "no stdout handle for build identity",
            ));
        }
    }
    Ok(())
}
