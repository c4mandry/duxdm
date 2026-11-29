//! Signal handling. SIGINT/SIGTERM/SIGHUP/SIGQUIT record the signal number
//! instead of killing duxdm mid-prompt: the UI loops poll `interrupted()`,
//! cancel the current prompt and exit cleanly — restoring the terminal on
//! the way out. Handlers are installed WITHOUT SA_RESTART so a blocked
//! read() returns EINTR immediately and the prompt reacts at once.

use std::sync::atomic::{AtomicI32, Ordering};

static PENDING: AtomicI32 = AtomicI32::new(0);

extern "C" fn on_signal(sig: libc::c_int) {
    // Lock-free atomic store: async-signal-safe.
    PENDING.store(sig, Ordering::SeqCst);
}

/// Install the recording handlers.
pub fn install() {
    unsafe {
        let mut sa: libc::sigaction = std::mem::zeroed();
        sa.sa_sigaction = on_signal as *const () as usize as libc::sighandler_t;
        sa.sa_flags = 0; // no SA_RESTART: blocked reads get EINTR
        libc::sigemptyset(&mut sa.sa_mask);
        for sig in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP, libc::SIGQUIT] {
            libc::sigaction(sig, &sa, std::ptr::null_mut());
        }
    }
}

/// Has a signal arrived since the last check? Consumes and returns it.
pub fn interrupted() -> Option<libc::c_int> {
    let v = PENDING.swap(0, Ordering::SeqCst);
    if v == 0 {
        None
    } else {
        Some(v)
    }
}

/// Put a consumed signal back so the next poll still sees it (used when a
/// deeper layer handled it but the main loop must also act on it).
pub fn pending_again(sig: libc::c_int) {
    PENDING.store(sig, Ordering::SeqCst);
}

/// SIGINT (^C) cancels the current prompt and redraws it (getty-like).
/// SIGTERM/SIGHUP/SIGQUIT mean the service wants duxdm to leave entirely.
pub fn is_fatal(sig: libc::c_int) -> bool {
    sig == libc::SIGTERM || sig == libc::SIGHUP || sig == libc::SIGQUIT
}
