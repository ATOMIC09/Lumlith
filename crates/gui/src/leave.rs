//! Ending the program at once, once all that must be kept is written.
//!
//! An ordinary exit would still run the clearing up of every library loaded, the graphics
//! driver's among them. So the system is asked to take the process away as it is.

/// Ends the program with this exit code; nothing is dropped and no library clears up.
#[cfg(windows)]
pub fn now(code: u32) -> ! {
    /// The class of the threads' priorities while they are being ended.
    const HIGH_PRIORITY: u32 = 0x80;

    // First, so that this thread itself is not kept waiting from here on.
    // SAFETY: the handle stands for this process and needs no closing.
    unsafe {
        SetPriorityClass(GetCurrentProcess(), HIGH_PRIORITY);
    }
    raise_threads();
    // SAFETY: all that is kept is in its files, so no thread holds anything that must be
    // finished.
    unsafe {
        TerminateProcess(GetCurrentProcess(), code);
    }
    // Only when the system refused.
    std::process::abort()
}

/// Ends the program with this exit code.
#[cfg(not(windows))]
pub fn now(code: u32) -> ! {
    std::process::exit(code as i32)
}

/// The system ends a process's threads one by one, each when it next gets to run. Some of the
/// graphics driver's and the shader compiler's run only when nothing else wants to, and on a busy
/// computer that is many seconds away: all are given an ordinary priority first.
#[cfg(windows)]
fn raise_threads() {
    const THREADS: u32 = 4;
    const SET_PRIORITY: u32 = 0x400;
    const NORMAL: i32 = 0;

    let process = std::process::id();
    let mut entry = ThreadEntry {
        size: size_of::<ThreadEntry>() as u32,
        ..ThreadEntry::default()
    };
    // SAFETY: the entry is writable and says its own size. A handle that could not be had is
    // one the next call refuses; the handles go with the process, a few lines further on.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(THREADS, 0);
        let mut more = Thread32First(snapshot, &mut entry);
        while more != 0 {
            if entry.process == process {
                SetThreadPriority(OpenThread(SET_PRIORITY, 0, entry.thread), NORMAL);
            }
            more = Thread32Next(snapshot, &mut entry);
        }
    }
}

/// `THREADENTRY32` of the system.
#[cfg(windows)]
#[repr(C)]
#[derive(Default)]
struct ThreadEntry {
    size: u32,
    usage: u32,
    thread: u32,
    process: u32,
    base_priority: i32,
    delta_priority: i32,
    flags: u32,
}

#[cfg(windows)]
type Handle = *mut std::ffi::c_void;

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> Handle;
    fn SetPriorityClass(process: Handle, class: u32) -> i32;
    fn TerminateProcess(process: Handle, code: u32) -> i32;
    fn CreateToolhelp32Snapshot(flags: u32, process: u32) -> Handle;
    fn Thread32First(snapshot: Handle, entry: *mut ThreadEntry) -> i32;
    fn Thread32Next(snapshot: Handle, entry: *mut ThreadEntry) -> i32;
    fn OpenThread(access: u32, inherit: i32, thread: u32) -> Handle;
    fn SetThreadPriority(thread: Handle, priority: i32) -> i32;
}
