//! Peak resident memory of the process.

/// The largest resident set size of this process so far, in bytes.
pub fn peak_resident_bytes() -> u64 {
    // SAFETY: getrusage writes a fully initialised rusage on success; a
    // zeroed struct is a valid value of that plain C type.
    let usage = unsafe {
        let mut usage: libc::rusage = std::mem::zeroed();
        if libc::getrusage(libc::RUSAGE_SELF, &mut usage) != 0 {
            return 0;
        }
        usage
    };
    let peak = u64::try_from(usage.ru_maxrss).unwrap_or(0);
    // macOS reports bytes, Linux kibibytes.
    if cfg!(target_os = "macos") {
        peak
    } else {
        peak * 1024
    }
}
