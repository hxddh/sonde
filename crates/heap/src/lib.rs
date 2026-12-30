//! One word to the C library's allocator. An analysis works on lists of a
//! word or two a request, each let go as soon as its step is done; glibc,
//! once it has seen one that large go, keeps the next ones in the heap of
//! the thread that made them, where they are of no use to another thread.
//! With the steps at once that was a third more memory at a million requests
//! (53.0: 437 MiB; 330 with this, 330 one step after another without).

/// From here on, what is large is the system's again as soon as it is let
/// go. Asked before a large run is read; asked again, it does nothing.
/// Elsewhere than glibc (musl, macOS, Windows) it is so already.
pub fn give_back() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        static ASKED: std::sync::Once = std::sync::Once::new();
        ASKED.call_once(|| {
            // Safety: mallopt takes two integers and the allocator's own
            // lock; it may be called at any time, from any thread
            #[allow(unsafe_code)]
            unsafe {
                libc::mallopt(libc::M_MMAP_THRESHOLD, 128 << 10);
            }
        });
    }
}
