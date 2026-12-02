//! duxdm — a simple, fast TUI display manager for the Linux console.
//!
//! Usage is just like getty: type a username, then the password, then pick
//! a desktop environment / window manager. Wayland sessions are executed
//! directly on the current VT; X11 sessions are started through xinit.
//!
//! Architecture:
//!   - The supervisor owns org.freedesktop.DisplayManager on the system bus
//!     (DEs' "switch user" / "lock screen" buttons call it) and forks:
//!   - one greeter worker on tty1 (the login/session loop), plus
//!   - extra greeters on freshly allocated VTs when a switch-user request
//!     arrives (the current session keeps running on its VT).
//!
//!   After a logout the greeter offers a password-only re-login for the
//!   same user (remembered session) — no session picker.

mod auth;
mod dbus;
mod launch;
mod sessions;
mod signals;
mod tui;

use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::process;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex};

use crate::sessions::SessionEntry;

/// Remembered login: after a logout the same user signs back in with only
/// a password — no username, no session picker. Per greeter worker.
struct LastLogin {
    username: String,
    session: Option<SessionEntry>,
}

fn main() {
    // CLI modes (parsed before the root check, like -v/--help).
    let args: Vec<String> = std::env::args().skip(1).collect();
    for (i, arg) in args.iter().enumerate() {
        match arg.as_str() {
            "-v" | "--version" => {
                println!("duxdm {}", env!("CARGO_PKG_VERSION"));
                process::exit(0);
            }
            "-h" | "--help" => {
                print_help();
                process::exit(0);
            }
            "--switch-greeter" => {
                // Ask the RUNNING duxdm for a fresh login screen on a new
                // VT (the current session keeps running). With an argument,
                // the greeter pre-fills that username.
                let user = args.get(i + 1).filter(|u| !u.is_empty()).cloned();
                process::exit(dbus::request_switch(user.as_deref()));
            }
            "--greeter-on" => {
                // Internal: a supervisor-spawned greeter on a dedicated VT.
                if let Some(vt) = args.get(i + 1)
                    && !vt.is_empty()
                {
                    // SAFETY: single-threaded at this point (fresh exec).
                    unsafe { std::env::set_var("DUXDM_VT", vt) };
                }
                // DUXDM_AS_USER: SwitchToUser(name) — pre-fill the user.
                if let Some(u) = args.get(i + 2)
                    && !u.is_empty()
                {
                    // SAFETY: as above.
                    unsafe { std::env::set_var("DUXDM_AS_USER", u) };
                }
                if unsafe { libc::geteuid() } != 0 {
                    process::exit(1);
                }
                greeter_body();
                return;
            }
            _ => {}
        }
    }

    // A display manager has to authenticate other users and change uid —
    // refuse to run unprivileged instead of failing mysteriously later.
    if unsafe { libc::geteuid() } != 0 {
        eprintln!("duxdm: must run as root (it logs in as other users).");
        process::exit(1);
    }

    supervisor();
}

fn print_help() {
    println!(
        "duxdm — simple TUI display manager\n\n\
Usage: duxdm\n\
       duxdm --switch-greeter [user]   running duxdm: fresh login screen\n\
                                       on a new VT (current session stays)\n\n\
Runs on the current tty (usually tty1 via duxdm.service). At the login\n\
prompt: q = hand the console to getty, r = restart the prompt,\n\
^C/^D = fresh prompt. After logout: type the password to sign back in as\n\
the same user with the same session; leave it empty for another user.\n\n\
Options:\n  -v, --version   print the version and exit\n  -h, --help      print this help and exit"
    );
}

// ── Supervisor ────────────────────────────────────────────────────────

/// Spawned greeter PIDs (signal-safe storage: plain atomics, no locks).
static GREETERS: [AtomicI32; 16] = [const { AtomicI32::new(0) }; 16];

fn track_greeter(pid: libc::c_int) {
    for slot in &GREETERS {
        if slot.load(Ordering::SeqCst) == 0 {
            slot.store(pid, Ordering::SeqCst);
            return;
        }
    }
}

/// Forks the tty1 greeter worker, serves the D-Bus DisplayManager
/// interface, and spawns extra greeters on free VTs for switch-user
/// requests. Forks happen ONLY here (single-threaded): the D-Bus thread
/// forwards requests through a self-pipe instead of forking itself.
fn supervisor() {
    // Self-pipe: the D-Bus thread writes switch-user requests; the
    // supervisor drains it and forks the greeters.
    let mut fds = [0i32; 2];
    unsafe { libc::pipe(fds.as_mut_ptr()) };
    let (read_fd, write_fd) = (fds[0], fds[1]);
    unsafe { libc::fcntl(read_fd, libc::F_SETFL, libc::O_NONBLOCK) };

    // D-Bus server thread.
    let wfd = Arc::new(Mutex::new(write_fd));
    let cb = {
        let wfd = Arc::clone(&wfd);
        move |user: Option<String>| {
            let mut bytes = user.unwrap_or_default().into_bytes();
            bytes.push(b'\n');
            if let Ok(fd) = wfd.lock()
                && !bytes.is_empty()
            {
                // SAFETY: write(2) is async-signal-safe; a short write to a
                // pipe this small cannot happen in practice.
                unsafe { libc::write(*fd, bytes.as_ptr() as *const libc::c_void, bytes.len()) };
            }
        }
    };
    let _ = std::thread::Builder::new()
        .name("duxdm-dbus".into())
        .spawn(move || dbus::serve(Box::new(cb)));

    // Forward fatal signals to the worker AND to every spawned greeter.
    // (Spawned greeters leave the service cgroup when their PAM session
    // opens — logind migrates them into the session scope — so systemd's
    // cgroup kill cannot reach them; we must signal them ourselves.)
    static WORKER: AtomicI32 = AtomicI32::new(0);
    extern "C" fn fwd_signal(sig: libc::c_int) {
        let worker = WORKER.load(Ordering::SeqCst);
        if worker > 0 {
            // SAFETY: kill(2) is async-signal-safe.
            unsafe { libc::kill(worker, sig) };
        }
        for slot in &GREETERS {
            let p = slot.load(Ordering::SeqCst);
            if p > 0 {
                // SAFETY: as above.
                unsafe { libc::kill(p, sig) };
            }
        }
    }
    unsafe {
        for sig in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP, libc::SIGQUIT] {
            libc::signal(sig, fwd_signal as *const () as usize as libc::sighandler_t);
        }
    }

    // systemd's StandardInput=tty can attach the console as THIS process's
    // controlling terminal — release it so the worker can acquire it in its
    // own session (pam_systemd needs the worker to own the VT). As a
    // session leader this raises SIGHUP on our process group; the handler
    // above absorbs it.
    unsafe { libc::ioctl(0, libc::TIOCNOTTY) };

    match unsafe { libc::fork() } {
        -1 => process::exit(1),
        0 => {
            // Worker: own the console as its controlling terminal.
            unsafe {
                libc::setsid(); // EPERM if already a session leader — harmless
                libc::ioctl(0, libc::TIOCSCTTY, 0);
                let pgid = libc::getpgrp();
                libc::tcsetpgrp(0, pgid);
            }
            greeter_body();
            process::exit(0);
        }
        pid => {
            WORKER.store(pid, Ordering::SeqCst);
            let mut status = 0;
            loop {
                // Drain switch-user requests from the D-Bus thread.
                let mut buf = [0u8; 256];
                loop {
                    let n = unsafe {
                        libc::read(
                            read_fd,
                            buf.as_mut_ptr() as *mut libc::c_void,
                            buf.len(),
                        )
                    };
                    if n <= 0 {
                        break;
                    }
                    let text = String::from_utf8_lossy(&buf[..n as usize]).to_string();
                    for line in text.lines() {
                        if line.is_empty() {
                            spawn_greeter(None);
                        } else {
                            spawn_greeter(Some(line.to_string()));
                        }
                    }
                }
                // Reap exited children (spawned greeters included) without
                // blocking; the supervisor only leaves when the tty1 worker
                // is gone.
                let r = unsafe { libc::waitpid(-1, &mut status, libc::WNOHANG) };
                if r == pid {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
            // The worker is gone: take every spawned greeter down with us
            // (their sessions too — each greeter kills its session's process
            // group on a fatal signal, same as the worker).
            for slot in &GREETERS {
                let p = slot.load(Ordering::SeqCst);
                if p > 0 {
                    unsafe { libc::kill(p, libc::SIGTERM) };
                }
            }
            process::exit(if libc::WIFEXITED(status) {
                libc::WEXITSTATUS(status)
            } else {
                1
            });
        }
    }
}

/// Allocate a free VT, switch the console to it, and run a fresh greeter
/// there. The caller's session (on its own VT) keeps running untouched —
/// this is the "switch user" primitive.
fn spawn_greeter(username: Option<String>) {
    let Some(vt) = allocate_vt() else {
        eprintln!("duxdm: no free VT for the login screen");
        return;
    };
    // Switch FIRST so tty0/active (and XDG_VTNR) is correct when the
    // greeter starts.
    activate_vt(&vt);
    match unsafe { libc::fork() } {
        -1 => eprintln!("duxdm: fork failed (greeter)"),
        0 => {
            // Child: new session, own the VT as controlling terminal, then
            // re-exec ourselves in greeter mode. Only async-signal-safe
            // calls between fork and exec (argv carries the state).
            unsafe { libc::setsid() };
            let dev = std::ffi::CString::new(format!("/dev/tty{vt}")).expect("vt name");
            let fd = unsafe { libc::open(dev.as_ptr(), libc::O_RDWR | libc::O_NOCTTY) };
            if fd < 0 {
                unsafe { libc::_exit(1) };
            }
            unsafe {
                libc::ioctl(fd, libc::TIOCSCTTY, 0);
                libc::dup2(fd, 0);
                libc::dup2(fd, 1);
                libc::dup2(fd, 2);
            }
            let exe = std::env::current_exe().unwrap_or_else(|_| "/usr/bin/duxdm".into());
            let mut cmd = std::process::Command::new(exe);
            cmd.arg("--greeter-on").arg(&vt);
            if let Some(u) = &username {
                cmd.arg("--as-user").arg(u);
            }
            let _ = cmd.exec();
            unsafe { libc::_exit(1) };
        }
        greeter_pid => {
            // Tracked so the supervisor can signal it on shutdown (it may
            // have left the service cgroup via its PAM session scope).
            track_greeter(greeter_pid);
        }
    }
}

/// Open the console for VT ioctls.
fn vt_fd() -> Option<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NONBLOCK)
        .open("/dev/console")
        .or_else(|_| {
            std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .custom_flags(libc::O_NONBLOCK)
                .open("/dev/tty0")
        })
        .ok()
}

/// The first unallocated VT (e.g. "7"), via VT_OPENQRY.
fn allocate_vt() -> Option<String> {
    const VT_OPENQRY: libc::c_ulong = 0x5600;
    let f = vt_fd()?;
    let mut n: libc::c_int = 0;
    if unsafe { libc::ioctl(f.as_raw_fd(), VT_OPENQRY, &mut n) } == 0 && n > 0 {
        Some(n.to_string())
    } else {
        None
    }
}

/// Switch the visible console to VT `vt` (VT_ACTIVATE).
fn activate_vt(vt: &str) {
    const VT_ACTIVATE: libc::c_ulong = 0x5606;
    if let Some(f) = vt_fd() {
        let n: libc::c_int = vt.parse().unwrap_or(0);
        if n > 0 {
            unsafe { libc::ioctl(f.as_raw_fd(), VT_ACTIVATE, n) };
        }
    }
}

// ── Greeter worker ────────────────────────────────────────────────────

/// The login/session loop on one VT (tty1 for the main worker, a free VT
/// for switch-user greeters).
fn greeter_body() {
    signals::install();
    // Drop leftover Xauthority files from crashed earlier runs.
    launch::clean_stale_auth_files();
    // pam_systemd honors these when creating the logind session.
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
    // A spawned greeter knows its VT explicitly (the console switch may
    // still be in flight when it starts).
    if let Ok(vt) = std::env::var("DUXDM_VT")
        && !vt.is_empty()
    {
        // SAFETY: as above.
        unsafe {
            std::env::set_var("XDG_VTNR", vt);
        }
    }

    let state = match tui::terminal_setup() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("duxdm: terminal setup failed: {e}");
            process::exit(1);
        }
    };

    // SwitchToUser(name) greeters pre-fill the user: the first screen is
    // the password-only prompt for that name.
    let mut last: Option<LastLogin> = std::env::var("DUXDM_AS_USER")
        .ok()
        .filter(|u| !u.is_empty())
        .map(|u| LastLogin {
            username: u,
            session: None,
        });

    loop {
        // A signal arrived while idle (or a fatal one wasn't consumed
        // elsewhere): leave cleanly, terminal restored.
        if let Some(sig) = signals::interrupted()
            && signals::is_fatal(sig)
        {
            break;
        }

        // A finished session may have left the tty in raw mode or with
        // echo off; reset to getty-like line editing before every prompt.
        tui::apply_login_mode(&state);

        // After a logout: password-only re-login for the same user.
        // Otherwise (or when the user asks for it): the full login screen.
        let login = match &last {
            Some(l) => {
                let session_name = l.session.as_ref().map(|s| s.name.as_str());
                match tui::relogin_screen(&state, &l.username, session_name) {
                    Ok(tui::ReloginOutcome::SameUser(password)) => tui::Login {
                        username: l.username.clone(),
                        password,
                    },
                    Ok(tui::ReloginOutcome::Full) => {
                        last = None;
                        match tui::login_screen(&state) {
                            Ok(l) => l,
                            Err(tui::LoginOutcome::Cancelled) => break,
                            Err(tui::LoginOutcome::Quit) => {
                                launch::quit_to_getty(&state);
                                break;
                            }
                        }
                    }
                    Ok(tui::ReloginOutcome::Quit) => {
                        launch::quit_to_getty(&state);
                        break;
                    }
                    Ok(tui::ReloginOutcome::Cancelled) | Err(()) => break,
                }
            }
            None => match tui::login_screen(&state) {
                Ok(l) => l,
                Err(tui::LoginOutcome::Cancelled) => break,
                Err(tui::LoginOutcome::Quit) => {
                    launch::quit_to_getty(&state);
                    break;
                }
            },
        };

        match auth::authenticate(&login.username, &login.password) {
            Err(e) => {
                println!("\nLogin incorrect ({e})");
                std::thread::sleep(std::time::Duration::from_secs(2));
                // `last` is untouched: a failed re-login shows the same
                // password-only prompt again.
            }
            Ok(mut client) => {
                // Re-login: reuse the remembered session when it still
                // exists on disk; otherwise fall back to the picker.
                let remembered = last.as_ref().and_then(|l| l.session.clone());
                let entry = match remembered {
                    Some(e) if sessions::discover().iter().any(|d| d.exec == e.exec) => {
                        Some(e)
                    }
                    _ => None,
                };
                let chosen = match entry {
                    Some(e) => Some(e),
                    None => match tui::session_menu(&sessions::discover()) {
                        Ok(Some(e)) => Some(e),
                        Ok(None) | Err(false) => None, // aborted
                        Err(true) => {
                            // Fatal signal during the menu: leave.
                            drop(client);
                            break;
                        }
                    },
                };
                if let Some(e) = chosen {
                    last = Some(LastLogin {
                        username: login.username.clone(),
                        session: Some(e.clone()),
                    });
                    launch::run_session(&e, &login.username, &mut client, &state);
                }
                drop(client); // user logged out: close the PAM session
            }
        }
    }

    tui::terminal_restore(&state);
}
