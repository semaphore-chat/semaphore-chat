//! Kernel memory settings for the app process.

/// Turns transparent huge pages off for this process (`PR_SET_THP_DISABLE`), before it maps
/// anything big. Many distributions (CachyOS, Arch with some kernels) set THP to `always`: every
/// 2 MiB-aligned stretch of anonymous memory the app touches can then be backed by a whole huge
/// page, and khugepaged folds sparse stretches into them. A 0.1.0 app that had been in a call had
/// 190 MB of its 266 MB resident in huge pages. The app gains nothing from them: its hot data is
/// small, and the GPU holds the big buffers. Returns whether it took.
///
/// The flag is inherited by child processes. The app's own restart into an updated AppImage runs
/// this function again, so it is unaffected. A browser
/// opened for a link goes through GPUI's `cx.open_url`, which spawns it inside GPUI where the app
/// can't hook the child (`pre_exec`), so such a child keeps THP off too: harmless for a browser
/// (a little more page-table overhead), and not worth replacing GPUI's launcher for.
#[cfg(target_os = "linux")]
pub fn disable_transparent_huge_pages() -> bool {
    // SAFETY: `PR_SET_THP_DISABLE` takes an integer flag and the three unused arguments as 0; it
    // only sets a flag on this process.
    unsafe { libc::prctl(libc::PR_SET_THP_DISABLE, 1, 0, 0, 0) == 0 }
}

/// Only Linux has the setting.
#[cfg(not(target_os = "linux"))]
pub fn disable_transparent_huge_pages() -> bool {
    false
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "linux")]
    #[test]
    fn the_kernel_takes_the_setting_and_reports_it() {
        assert!(super::disable_transparent_huge_pages());
        // SAFETY: `PR_GET_THP_DISABLE` takes no arguments and returns the flag.
        let flag = unsafe { libc::prctl(libc::PR_GET_THP_DISABLE, 0, 0, 0, 0) };
        assert_eq!(flag, 1);
    }
}
