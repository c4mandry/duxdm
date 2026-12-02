//! Terminal handling and the two UI screens:
//!   login_screen()  — username + password prompts (canonical mode, getty-like)
//!   session_menu()  — arrow-key list of available DE/WM sessions (raw mode)

use std::io::{self, Write};
use std::os::fd::{AsRawFd, BorrowedFd};

use nix::sys::termios::{tcgetattr, tcsetattr, SetArg, Termios};
use nix::sys::termios::{ControlFlags, InputFlags, LocalFlags};

use crate::signals;

pub struct TerminalState {
    pub(crate) fd: i32,
    pub(crate) original: Termios,
}

pub enum LoginOutcome {
    Cancelled,
    Quit,
}

pub struct Login {
    pub username: String,
    pub password: String,
}

/// nix 0.32 termios functions take `impl AsFd` — wrap our raw fd.
fn as_fd(fd: i32) -> BorrowedFd<'static> {
    // SAFETY: the fd stays open for the whole duxdm process lifetime.
    unsafe { BorrowedFd::borrow_raw(fd) }
}

/// Save the terminal state and put the tty into getty-like canonical mode
/// (line editing with echo; ISIG stays on so ^C raises SIGINT, which our
/// flag-setting handler turns into a cancel).
pub fn terminal_setup() -> io::Result<TerminalState> {
    let fd = io::stdin().as_raw_fd();
    let original = tcgetattr(as_fd(fd)).map_err(io_err)?;

    let state = TerminalState { fd, original };
    apply_login_mode(&state);
    Ok(state)
}

/// Restore whatever the terminal looked like before duxdm started.
pub fn terminal_restore(state: &TerminalState) {
    let _ = tcsetattr(as_fd(state.fd), SetArg::TCSANOW, &state.original);
}

/// Canonical mode with echo — normal line editing like agetty. ISIG stays
/// on: ^C raises SIGINT, the handler sets the interrupt flag, the blocked
/// read returns EINTR and the prompt cancels. ICRNL is kept enabled: the
/// line discipline maps Enter (CR) to NL, which is what terminates a
/// canonical-mode line.
pub fn apply_login_mode(state: &TerminalState) {
    let mut t = state.original.clone();
    t.control_flags &= !(ControlFlags::CSIZE | ControlFlags::PARENB);
    t.control_flags |= ControlFlags::CS8;
    t.input_flags &= !(InputFlags::ISTRIP | InputFlags::INLCR | InputFlags::IGNCR | InputFlags::IXON);
    t.input_flags |= InputFlags::ICRNL;
    t.local_flags &= !(LocalFlags::ICANON | LocalFlags::ECHO | LocalFlags::ECHONL);
    t.local_flags |= LocalFlags::ICANON | LocalFlags::ECHO | LocalFlags::ISIG;
    let _ = tcsetattr(as_fd(state.fd), SetArg::TCSANOW, &t);

    // A finished session set itself as the tty's foreground process group;
    // take it back so the login prompt's reads are not stopped by SIGTTIN.
    // Reclaiming the foreground from a background group raises SIGTTOU —
    // ignore it for this call (the worker never does job control itself).
    unsafe {
        libc::signal(libc::SIGTTOU, libc::SIG_IGN);
        libc::tcsetpgrp(state.fd, libc::getpgrp());
    }

    // A crashed session can leave the console in graphics mode or the
    // keyboard in raw (scancode) mode: text would not render, keys would
    // type garbage, and Ctrl+Alt+Fn switching would misbehave. Reset both
    // so every login screen starts from a sane console.
    // (VT console ioctls from <linux/kd.h> — not in the libc crate.)
    const KDSETMODE: libc::c_ulong = 0x4B3A;
    const KD_TEXT: libc::c_ulong = 0x00;
    const KDSKBMODE: libc::c_ulong = 0x4B45;
    const K_XLATE: libc::c_ulong = 0x01;
    unsafe {
        libc::ioctl(state.fd, KDSETMODE, KD_TEXT);
        libc::ioctl(state.fd, KDSKBMODE, K_XLATE);
    }
}

fn set_raw(state: &TerminalState) -> io::Result<()> {
    let mut t = state.original.clone();
    t.control_flags &= !(ControlFlags::CSIZE | ControlFlags::PARENB);
    t.control_flags |= ControlFlags::CS8;
    t.input_flags &= !(InputFlags::ISTRIP | InputFlags::INLCR | InputFlags::IGNCR | InputFlags::ICRNL | InputFlags::IXON);
    t.local_flags &= !(LocalFlags::ICANON | LocalFlags::ECHO | LocalFlags::ECHONL | LocalFlags::ISIG);
    tcsetattr(as_fd(state.fd), SetArg::TCSANOW, &t).map_err(io_err)
}

fn set_echo(state: &TerminalState, on: bool) -> io::Result<()> {
    let mut t = tcgetattr(as_fd(state.fd)).map_err(io_err)?;
    if on {
        t.local_flags |= LocalFlags::ECHO;
    } else {
        t.local_flags &= !LocalFlags::ECHO;
    }
    tcsetattr(as_fd(state.fd), SetArg::TCSANOW, &t).map_err(io_err)
}

/// What read_line saw: a completed line, an interrupt (^C / ^D), a fatal
/// signal (SIGTERM/SIGHUP/SIGQUIT — the service wants duxdm to leave),
/// or end-of-input (the tty is gone).
pub enum Line {
    Text(String),
    Interrupt,
    Fatal,
    Eof,
}

/// Read one line in canonical mode. `echo` controls duxdm's own character
/// echo (the password prompt passes false; the tty's ECHO flag is off there
/// too).
fn read_line(echo: bool) -> io::Result<Line> {
    let fd = io::stdin().as_raw_fd();
    let mut buf = Vec::new();
    let mut b = [0u8; 1];
    loop {
        if let Some(sig) = signals::interrupted() {
            // SIGTERM/SIGHUP/SIGQUIT exit; ^C cancels the prompt.
            if signals::is_fatal(sig) {
                return Ok(Line::Fatal);
            }
            return Ok(Line::Interrupt);
        }
        match nix::unistd::read(as_fd(fd), &mut b) {
            Ok(0) => return Ok(Line::Eof), // EOF: the tty went away
            Ok(_) => {}
            Err(nix::errno::Errno::EINTR) => continue, // loop top checks the flag
            Err(e) => return Err(io_err(e)),
        }
        match b[0] {
            b'\n' | b'\r' => {
                println!();
                return Ok(Line::Text(String::from_utf8_lossy(&buf).trim().to_string()));
            }
            0x03 | 0x04 => {
                // ^C / ^D cancels the prompt
                println!();
                return Ok(Line::Interrupt);
            }
            0x7f | 0x08 => {
                // backspace
                if buf.pop().is_some()
                    && echo {
                        print!("\x08 \x08");
                        io::stdout().flush()?;
                    }
            }
            _ => {
                // Printable only — no control characters in a username/password.
                if (0x20..0x7f).contains(&b[0]) {
                    buf.push(b[0]);
                    if echo {
                        print!("{}", b[0] as char);
                        io::stdout().flush()?;
                    }
                }
            }
        }
    }
}

/// Draw the login banner (fresh screen).
fn draw_login() {
    print!("\x1b[2J\x1b[H");
    print!("\x1b[1mduxdm\x1b[0m — log in  (q = getty, r = restart, ^C = new prompt)\n\n");
    io::stdout().flush().ok();
}

/// Username + password prompt, exactly like getty. `q` at the login prompt
/// quits duxdm (main() hands the console to getty); `r` redraws a fresh
/// prompt; ^C/^D/interrupts redraw too; EOF (tty gone) cancels.
pub fn login_screen(state: &TerminalState) -> Result<Login, LoginOutcome> {
    draw_login();

    loop {
        print!("login: ");
        io::stdout().flush().ok();
        let username = match read_line(true) {
            Ok(Line::Text(t)) => t,
            Ok(Line::Interrupt) => {
                draw_login(); // ^C / ^D — fresh prompt, like getty
                continue;
            }
            Ok(Line::Fatal) => return Err(LoginOutcome::Cancelled), // SIGTERM & co
            _ => return Err(LoginOutcome::Cancelled), // EOF: tty gone
        };
        if username.is_empty() {
            continue;
        }
        if username == "q" {
            return Err(LoginOutcome::Quit);
        }
        if username == "r" {
            draw_login(); // restart the login screen
            continue;
        }

        print!("password: ");
        io::stdout().flush().ok();
        // Hide the password while typing; restore echo right after.
        set_echo(state, false).ok();
        let password = match read_line(false) {
            Ok(Line::Text(t)) => t,
            Ok(Line::Interrupt) => {
                set_echo(state, true).ok();
                draw_login();
                continue;
            }
            Ok(Line::Fatal) => {
                set_echo(state, true).ok();
                return Err(LoginOutcome::Cancelled);
            }
            _ => {
                set_echo(state, true).ok();
                return Err(LoginOutcome::Cancelled);
            }
        };
        set_echo(state, true).ok();
        if password.is_empty() {
            println!("\nLogin incorrect");
            continue;
        }

        return Ok(Login { username, password });
    }
}

/// Interactive DE/WM picker. Returns the chosen entry, None when aborted,
/// or Err(true) when a fatal signal (SIGTERM & co) arrived — the caller
/// must leave without drawing another screen.
pub fn session_menu(
    entries: &[crate::sessions::SessionEntry],
) -> Result<Option<crate::sessions::SessionEntry>, bool> {
    if entries.is_empty() {
        println!();
        println!("No desktop sessions found.");
        println!("Install a DE/WM, or check /usr/share/wayland-sessions and");
        println!("/usr/share/xsessions for .desktop entries.");
        std::thread::sleep(std::time::Duration::from_secs(3));
        return Ok(None);
    }

    let fd = io::stdin().as_raw_fd();
    let Ok(original) = tcgetattr(as_fd(fd)) else {
        return Ok(None);
    };
    let state = TerminalState { fd, original: original.clone() };
    if set_raw(&state).is_err() {
        return Ok(None);
    }
    let result = menu_loop(entries);
    // Restore the terminal regardless of how the menu ended.
    let _ = tcsetattr(as_fd(fd), SetArg::TCSANOW, &original);
    result
}

fn menu_loop(entries: &[crate::sessions::SessionEntry]) -> Result<Option<crate::sessions::SessionEntry>, bool> {
    let mut sel = 0usize;
    let mut b = [0u8; 16];
    let fd = io::stdin().as_raw_fd();
    loop {
        draw_menu(entries, sel);
        let n = match nix::unistd::read(as_fd(fd), &mut b) {
            Ok(n) => n,
            Err(nix::errno::Errno::EINTR) => {
                if let Some(sig) = signals::interrupted() {
                    // Err(true) = fatal: the service wants duxdm to leave.
                    return Err(signals::is_fatal(sig));
                }
                continue;
            }
            Err(_) => return Ok(None),
        };
        if n == 0 {
            return Ok(None);
        }
        match b[0] {
            b'q' | 0x03 | 0x04 => return Ok(None),
            0x1b if n >= 3 && b[1] == b'[' => match b[2] {
                b'A' => sel = sel.saturating_sub(1),
                b'B' => sel = (sel + 1).min(entries.len() - 1),
                _ => {}
            },
            b'\n' | b'\r' => return Ok(Some(entries[sel].clone())),
            c @ b'1'..=b'9' => {
                let idx = (c - b'1') as usize;
                if idx < entries.len() {
                    return Ok(Some(entries[idx].clone()));
                }
            }
            _ => {}
        }
    }
}

fn draw_menu(entries: &[crate::sessions::SessionEntry], sel: usize) {
    print!("\x1b[2J\x1b[H");
    println!("\x1b[1mduxdm\x1b[0m — choose a session\n");
    for (i, e) in entries.iter().enumerate() {
        let kind = if e.wayland { "wayland" } else { "x11" };
        if i == sel {
            println!("\x1b[7m> {}. {}\x1b[0m  \x1b[2m({})\x1b[0m", i + 1, e.name, kind);
        } else {
            println!("  {}. {}  \x1b[2m({})\x1b[0m", i + 1, e.name, kind);
        }
    }
    println!("\n↑/↓ or 1-9 to select, Enter to start, q to abort.");
    io::stdout().flush().ok();
}

/// What the re-login (post-logout) screen decided.
pub enum ReloginOutcome {
    /// The same user typed a password — authenticate and start the
    /// remembered session again.
    SameUser(String),
    /// Empty line (or ^C/^D): leave this screen for the full login flow
    /// (different user / different session).
    Full,
    /// "q" alone: hand the console to getty.
    Quit,
    /// Fatal signal / tty gone.
    Cancelled,
}

/// After a session logs out, offer the SAME user a password-only prompt:
/// no session picker, no username — Enter re-signs them in with the
/// remembered session (like a locked screen, but unlocked-by-password).
/// An empty password line (or ^C/^D) falls back to the full login screen;
/// "q" alone hands the console to getty.
pub fn relogin_screen(
    state: &TerminalState,
    username: &str,
    session_name: Option<&str>,
) -> Result<ReloginOutcome, ()> {
    print!("\x1b[2J\x1b[H");
    print!("\x1b[1mduxdm\x1b[0m — logged out\n\n");
    match session_name {
        Some(s) => println!("Sign in again as \x1b[1m{username}\x1b[0m ({s})"),
        None => println!("Sign in again as \x1b[1m{username}\x1b[0m"),
    }
    println!("\nEnter = sign in · empty line = different user · q = console\n");
    io::stdout().flush().ok();

    // One password entry: every outcome returns (a wrong password makes
    // main() loop back and redraw this screen).
    print!("password: ");
    io::stdout().flush().ok();
    set_echo(state, false).ok();
    let line = match read_line(false) {
        Ok(Line::Text(t)) => t,
        Ok(Line::Interrupt) => {
            set_echo(state, true).ok();
            return Ok(ReloginOutcome::Full);
        }
        Ok(Line::Fatal) => {
            set_echo(state, true).ok();
            return Ok(ReloginOutcome::Cancelled);
        }
        _ => {
            set_echo(state, true).ok();
            return Ok(ReloginOutcome::Cancelled);
        }
    };
    set_echo(state, true).ok();
    if line.is_empty() {
        return Ok(ReloginOutcome::Full);
    }
    if line == "q" {
        return Ok(ReloginOutcome::Quit);
    }
    Ok(ReloginOutcome::SameUser(line))
}

fn io_err(e: nix::errno::Errno) -> io::Error {
    io::Error::other(e.to_string())
}
