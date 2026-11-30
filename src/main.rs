//! duxdm — a simple, fast TUI display manager for the Linux console.
//!
//! Usage is just like getty: type a username, then the password, then pick
//! a desktop environment / window manager. Wayland sessions are executed
//! directly on the current VT; X11 sessions are started through xinit.

mod auth;
mod launch;
mod sessions;
mod signals;
mod tui;

use std::process;

fn main() {
    // A display manager has to authenticate other users and change uid —
    // refuse to run unprivileged instead of failing mysteriously later.
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "-v" | "--version" => {
                println!("duxdm {}", env!("CARGO_PKG_VERSION"));
                process::exit(0);
            }
            "-h" | "--help" => {
                println!(
                    "duxdm — simple TUI display manager\n\n\
Usage: duxdm\n\n\
Runs on the current tty (usually tty1 via duxdm.service). At the login\n\
prompt: q = hand the console to getty, r = restart the prompt,\n\
^C/^D = fresh prompt.\n\n\
Options:\n  -v, --version   print the version and exit\n  -h, --help      print this help and exit"
                );
                process::exit(0);
            }
            _ => {}
        }
    }

    if unsafe { libc::geteuid() } != 0 {
        eprintln!("duxdm: must run as root (it logs in as other users).");
        process::exit(1);
    }

    signals::install();

    // systemd's StandardInput=tty can attach the console as THIS process's
    // controlling terminal — in systemd's own session. Release it so the
    // worker below can acquire it in its own session (a tty can only be
    // the controlling terminal of one session; pam_systemd needs the
    // worker to own the VT). When the caller is a session leader this also
    // raises SIGHUP on our process group — the handler above absorbs it.
    unsafe { libc::ioctl(0, libc::TIOCNOTTY) };
    let _ = signals::interrupted(); // clear the TIOCNOTTY SIGHUP, if any

    // Fork once: the child acquires a session and the console as its
    // CONTROLLING terminal. pam_systemd/logind needs that to create the
    // user's session ON seat0 with the right VT — without it, Wayland/X11
    // sessions get a seat-less logind session and cannot take the VT or
    // input devices. The original process stays as a supervisor, forwards
    // signals to the worker and passes on the exit status (keeps systemd's
    // main-PID tracking intact).
    static WORKER: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);
    extern "C" fn fwd_signal(sig: libc::c_int) {
        let worker = WORKER.load(std::sync::atomic::Ordering::SeqCst);
        if worker > 0 {
            // SAFETY: kill(2) is async-signal-safe.
            unsafe { libc::kill(worker, sig) };
        }
    }
    match unsafe { libc::fork() } {
        -1 => process::exit(1),
        0 => {}
        pid => {
            WORKER.store(pid, std::sync::atomic::Ordering::SeqCst);
            unsafe {
                for sig in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP, libc::SIGQUIT] {
                    libc::signal(sig, fwd_signal as *const () as usize as libc::sighandler_t);
                }
            }
            let mut status = 0;
            loop {
                let r = unsafe { libc::waitpid(pid, &mut status, 0) };
                if r != -1 {
                    break;
                }
                if std::io::Error::last_os_error().raw_os_error() != Some(libc::EINTR) {
                    break;
                }
            }
            process::exit(if libc::WIFEXITED(status) {
                libc::WEXITSTATUS(status)
            } else {
                1
            });
        }
    }
    unsafe {
        libc::setsid(); // EPERM if already a session leader — harmless
        // stdin is the console (StandardInput=tty); make it the ctty.
        libc::ioctl(0, libc::TIOCSCTTY, 0);
        // Put our (new) process group in the tty's foreground so reads
        // are not stopped by SIGTTIN.
        let pgid = libc::getpgrp();
        libc::tcsetpgrp(0, pgid);
    }
    // Drop leftover Xauthority files from crashed earlier runs.
    launch::clean_stale_auth_files();
    // pam_systemd also honors these when creating the logind session.
    // XDG_SESSION_CLASS matters most: without it, a root caller gets a
    // class=manager session, which logind forbids from changing session
    // type or taking device control (breaks Wayland/X11 compositors).
    // SAFETY: single-threaded, before any threads exist.
    unsafe {
        std::env::set_var("XDG_SEAT", "seat0");
        std::env::set_var("XDG_SESSION_CLASS", "user");
    }
    if let Ok(active) = std::fs::read_to_string("/sys/class/tty/tty0/active") {
        let vt = active.trim().trim_start_matches("tty").to_string();
        if !vt.is_empty() {
            // SAFETY: as above.
            unsafe {
                std::env::set_var("XDG_VTNR", vt);
            }
        }
    }

    let state = match tui::terminal_setup() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("duxdm: terminal setup failed: {e}");
            process::exit(1);
        }
    };

    loop {
        // A signal arrived while idle (or a fatal one wasn't consumed
        // elsewhere): leave cleanly, terminal restored.
        if let Some(sig) = signals::interrupted()
            && signals::is_fatal(sig) {
                break;
            }
            // ^C between screens: redraw the login screen instead.

        // A finished session may have left the tty in raw mode or with
        // echo off; reset to getty-like line editing before every prompt.
        tui::apply_login_mode(&state);

        let login = match tui::login_screen(&state) {
            Ok(l) => l,
            Err(tui::LoginOutcome::Cancelled) => break, // EOF / SIGTERM: leave
            Err(tui::LoginOutcome::Quit) => {
                // q: hand the console back to a normal getty. The worker
                // execs agetty (never returns); the supervisor waits, so
                // `systemctl restart duxdm` brings duxdm back.
                launch::quit_to_getty(&state);
                break;
            }
        };

        match auth::authenticate(&login.username, &login.password) {
            Err(e) => {
                println!("\nLogin incorrect ({e})");
                std::thread::sleep(std::time::Duration::from_secs(2));
            }
            Ok(mut client) => match tui::session_menu(&sessions::discover()) {
                Ok(None) | Err(false) => drop(client), // aborted: close the PAM session
                Err(true) => {
                    // Fatal signal during the menu: leave.
                    drop(client);
                    break;
                }
                Ok(Some(entry)) => {
                    launch::run_session(&entry, &login.username, &mut client, &state);
                    drop(client); // user logged out: close the PAM session
                }
            },
        }
    }

    tui::terminal_restore(&state);
}
