//! How much memory the program takes up and how to give back what is left over.

#[cfg(windows)]
use windows_sys::Win32::System::Memory::{HeapOptimizeResources, HeapSetInformation};
#[cfg(windows)]
use windows_sys::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
#[cfg(windows)]
use windows_sys::Win32::System::Threading::GetCurrentProcess;

/// Gives back to Linux what has already been freed. Without this request the C library keeps the space to use again.
#[cfg(unix)]
pub fn give_back() {
    // Only glibc has this function. With musl the large space already goes back on its own.
    #[cfg(target_env = "gnu")]
    // SAFETY: the call only touches what has already been freed.
    unsafe {
        libc::malloc_trim(0);
    }
}

/// Makes all threads take memory from the same place. glibc gives each one a chunk, and what is left over in these chunks is out of reach of [`give_back`]: with a million files, the idle service took up 7 MB instead of 1.4. Has to come before the first thread.
#[cfg(unix)]
pub fn share_one_heap() {
    #[cfg(target_env = "gnu")]
    // SAFETY: the call only passes two numbers. If it fails, everything stays as it was.
    unsafe {
        libc::mallopt(libc::M_ARENA_MAX, 1);
    }
}

/// The numbers of this process, in bytes, as Linux counts them.
#[cfg(unix)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Usage {
    /// The part only it uses.
    pub private: u64,
    /// What is in memory now, with the part of the index that has been read.
    pub resident: u64,
}

#[cfg(unix)]
pub fn usage() -> Usage {
    let text = std::fs::read_to_string("/proc/self/smaps_rollup").unwrap_or_default();
    let read = |name: &str| {
        let line = text.lines().find_map(|line| line.strip_prefix(name));
        let number = line.and_then(|line| line.trim_end_matches("kB").trim().parse::<u64>().ok());
        number.unwrap_or_default() * 1024
    };
    Usage {
        private: read("Private_Clean:") + read("Private_Dirty:"),
        resident: read("Rss:"),
    }
}

/// Gives back to Windows what has already been freed. Without this request it keeps the space reserved for the program, betting it will be used again soon.
#[cfg(windows)]
pub fn give_back() {
    // The version of the structure and the options, which do not exist yet.
    let how: [u32; 2] = [1, 0];
    // SAFETY: the structure has the size passed, and the null address means all of the program's memory. If it fails, everything stays as it was.
    unsafe {
        HeapSetInformation(
            std::ptr::null_mut(),
            HeapOptimizeResources,
            (&raw const how).cast(),
            size_of_val(&how),
        );
    }
}

/// The numbers of this process: `PrivateUsage` is the memory only it uses.
#[cfg(windows)]
pub fn usage() -> PROCESS_MEMORY_COUNTERS_EX {
    let mut info = PROCESS_MEMORY_COUNTERS_EX::default();
    // SAFETY: the structure has the size passed and is only filled in. Its first part is the common structure.
    unsafe {
        GetProcessMemoryInfo(
            GetCurrentProcess(),
            (&raw mut info).cast::<PROCESS_MEMORY_COUNTERS>(),
            size_of_val(&info) as u32,
        );
    }
    info
}
