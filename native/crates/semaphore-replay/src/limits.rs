//! Limits, the monotonic clock and free disk space, each replaceable for tests.

use std::io;
use std::path::Path;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

/// How much to keep and how much room to leave on disk.
#[derive(Debug, Clone)]
pub struct Limits {
    /// How much recording time to keep. One more file is kept beyond this.
    pub keep: Duration,
    /// The largest total size of all files in the buffer folder.
    pub max_total_bytes: u64,
    /// Starting needs at least this much free space.
    pub min_free_to_start: u64,
    /// Recording stops when free space falls below this.
    pub min_free_after: u64,
    /// A new file starts after this much recording time on a track.
    pub roll_interval: Duration,
    /// How often free space is checked while recording.
    pub free_check_interval: Duration,
    /// The byte cap for records waiting for the writer thread.
    pub queue_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            keep: Duration::from_secs(10 * 60),
            max_total_bytes: 2_500_000_000,
            min_free_to_start: 5_000_000_000,
            min_free_after: 2_000_000_000,
            roll_interval: Duration::from_secs(30),
            free_check_interval: Duration::from_secs(30),
            queue_bytes: 32 * 1024 * 1024,
        }
    }
}

impl Limits {
    pub(crate) fn micros(duration: Duration) -> u64 {
        duration.as_micros().min(u128::from(u64::MAX)) as u64
    }
}

/// The app's monotonic clock, in microseconds.
pub trait Clock: Send + Sync {
    fn now_micros(&self) -> u64;
}

/// The real monotonic clock, counting from the first call.
#[derive(Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_micros(&self) -> u64 {
        static START: LazyLock<Instant> = LazyLock::new(Instant::now);
        START.elapsed().as_micros() as u64
    }
}

/// Free space on the filesystem holding a path.
pub trait DiskSpace: Send + Sync {
    fn free_bytes(&self, path: &Path) -> io::Result<u64>;
}

/// The real filesystem's free space.
#[derive(Debug, Default)]
pub struct OsDiskSpace;

#[cfg(unix)]
impl DiskSpace for OsDiskSpace {
    fn free_bytes(&self, path: &Path) -> io::Result<u64> {
        use std::os::unix::ffi::OsStrExt;
        let c_path = std::ffi::CString::new(path.as_os_str().as_bytes())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path has a NUL byte"))?;
        // SAFETY: `statvfs` writes into the initialized struct, and the path is a valid C string.
        let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
        let status = unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) };
        if status != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(stat.f_bavail as u64 * stat.f_frsize as u64)
    }
}

#[cfg(windows)]
impl DiskSpace for OsDiskSpace {
    fn free_bytes(&self, path: &Path) -> io::Result<u64> {
        use std::os::windows::ffi::OsStrExt;
        let wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut free = 0u64;
        // SAFETY: the path is NUL terminated and `free` is a valid out pointer.
        let ok = unsafe {
            windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
                wide.as_ptr(),
                &mut free,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(free)
        }
    }
}
