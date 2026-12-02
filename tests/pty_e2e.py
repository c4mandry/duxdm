#!/usr/bin/env python3
"""End-to-end duxdm test driven through a pseudo-terminal.

Run as root:
    ./tests/setup.sh          # once, with sudo
    sudo ./tests/pty_e2e.py

Exercises the full getty-like flow:
  1. wrong password  -> "Login incorrect" -> re-prompt
  2. echo off while the password is typed, echo restored afterwards
  3. session menu shows wayland + x11 entries
  4. picking a session execs it as the user, then returns to login
  5. ^C at the login prompt cancels cleanly (exit 0, tty restored)
"""

import fcntl
import os
import pty
import select
import struct
import subprocess
import sys
import termios
import time

BIN = os.environ.get(
    "DUXDM_BIN",
    os.path.join(
        os.path.dirname(os.path.dirname(os.path.abspath(__file__))),
        "target",
        "release",
        "duxdm",
    ),
)
USER = "duxdmtest"
PW = "duxdmtest123"

FAILURES = []


def check(name, cond, extra=""):
    tag = "ok" if cond else "FAIL"
    print(f"[{tag}] {name}" + (f" — {extra}" if extra and not cond else ""))
    if not cond:
        FAILURES.append(name)


def expect(fd, needle, timeout=12.0, label=""):
    buf = b""
    deadline = time.time() + timeout
    while time.time() < deadline:
        r, _, _ = select.select([fd], [], [], 0.2)
        if r:
            try:
                chunk = os.read(fd, 65536)
            except OSError:
                chunk = b""
            if not chunk:
                break
            buf += chunk
            if needle.encode() in buf:
                return buf
    raise AssertionError(
        f"did not see {needle!r} ({label}) within {timeout}s; got: {buf!r}"
    )


def send(fd, data):
    os.write(fd, data)


def echo_state(fd):
    return bool(termios.tcgetattr(fd)[3] & termios.ECHO)


def wait_echo_off(fd, timeout=3.0):
    deadline = time.time() + timeout
    while time.time() < deadline:
        if not echo_state(fd):
            return True
        time.sleep(0.05)
    return False


def wait_echo_on(fd, timeout=3.0):
    deadline = time.time() + timeout
    while time.time() < deadline:
        if echo_state(fd):
            return True
        time.sleep(0.05)
    return False


def spawn():
    pid, master = pty.fork()
    if pid == 0:
        os.environ["DUXDM_WAYLAND_SESSIONS"] = "/tmp/duxdm-test/wayland-sessions"
        os.environ["DUXDM_XSESSIONS"] = "/tmp/duxdm-test/xsessions"
        os.environ["TERM"] = "linux"
        # Test hooks: stub the X server (dangerous on a real VT) and the
        # getty the q-quit path execs.
        os.environ["DUXDM_XSERVER"] = "/bin/false"
        os.environ["DUXDM_GETTY"] = "/tmp/duxdm-test/fake-getty"
        os.execv(BIN, [BIN])
    return pid, master


def main():
    pid, master = spawn()

    pending = b""

    def expect_buffered(fd, needle, timeout=12.0, label=""):
        nonlocal pending
        nonlocal consumed
        deadline = time.time() + timeout
        # Match only against output produced after the previous match: a
        # stale needle from an earlier phase would match instantly and
        # desync the whole scenario. Everything before the watermark stays
        # in `pending` (later asserts may still need earlier lines), but is
        # never matched again.
        while needle.encode() not in pending[consumed:]:
            if time.time() > deadline:
                raise AssertionError(
                    f"did not see {needle!r} ({label}) within {timeout}s; got: {pending[consumed:]!r}"
                )
            r, _, _ = select.select([fd], [], [], 0.2)
            if r:
                try:
                    chunk = os.read(fd, 65536)
                except OSError:
                    chunk = b""
                if not chunk:
                    break
                pending += chunk
        if needle.encode() not in pending[consumed:]:
            raise AssertionError(
                f"did not see {needle!r} ({label}); got: {pending[consumed:]!r}"
            )
        idx = pending.index(needle.encode(), consumed) + len(needle.encode())
        consumed = idx
        return pending

    try:
        fcntl.ioctl(master, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 80, 0, 0))
        orig_echo = echo_state(master)
        consumed = 0

        # 1. first prompt
        expect_buffered(master, "login:", label="first login prompt")

        # 2. wrong password
        send(master, USER.encode() + b"\r")
        expect_buffered(master, "password:", label="password prompt (bad pw)")
        check("password echo off while typing", wait_echo_off(master))
        send(master, b"WRONG\r")
        expect_buffered(master, "Login incorrect", label="bad password rejected")
        expect_buffered(master, "login:", label="re-prompt after bad password")
        check("echo restored after bad login", wait_echo_on(master))

        # 3. correct password
        send(master, USER.encode() + b"\r")
        expect_buffered(master, "password:", label="password prompt (good pw)")
        check("password echo off (good pw)", wait_echo_off(master))
        send(master, PW.encode() + b"\r")
        expect_buffered(master, "choose a session", label="session menu")
        expect_buffered(master, "TestSession", label="wayland entry listed")
        expect_buffered(master, "Broken X11", label="x11 entry listed")

        # 4. start the fake wayland session (TestSession; entries are
        #    sorted: 1 Sleeper, 2 TestSession, 3 UIDProbe, 4 Broken X11)
        send(master, b"2\r")
        expect_buffered(master, "DUXDM-SESSION-RAN", label="session executed")
        expect_buffered(master, "RUNTIME-OK", label="XDG_RUNTIME_DIR set")
        expect_buffered(master, "SEAT-OK", label="XDG_SEAT set")
        expect_buffered(master, "VTNR-OK", label="XDG_VTNR set")
        pending = b""; consumed = 0  # drop stale output; wait for the re-login screen
        expect_buffered(master, "logged out", label="re-login screen after logout")
        expect_buffered(master, "TestSession", label="re-login shows the remembered session")
        expect_buffered(master, "password:", label="re-login password prompt")
        check("password echo hidden on the re-login screen", wait_echo_off(master))

        # 4.1. password-only re-login: same user, SAME session, no menu.
        check("password echo off (re-login)", wait_echo_off(master))
        send(master, PW.encode() + b"\r")
        expect_buffered(master, "DUXDM-SESSION-RAN", label="re-login started the session again")
        pending = b""; consumed = 0
        expect_buffered(master, "logged out", label="re-login screen after 2nd logout")

        # 4.2. wrong password on the re-login screen stays on it.
        send(master, b"WRONG\r")
        expect_buffered(master, "Login incorrect", label="re-login rejects a bad password")
        pending = b""; consumed = 0
        expect_buffered(master, "logged out", label="re-login screen again after bad pw")
        expect_buffered(master, "password:", label="re-login password prompt (2)")

        # 4b. Empty line on the re-login screen → the FULL login flow
        #     (different user / different session).
        send(master, b"\r")
        expect_buffered(master, "login:", label="full login after empty re-login line")
        send(master, USER.encode() + b"\r")
        expect_buffered(master, "password:", label="password prompt (x11)")
        check("password echo off (x11)", wait_echo_off(master))
        send(master, PW.encode() + b"\r")
        expect_buffered(master, "choose a session", label="session menu (x11)")
        send(master, b"4\r")
        # X11 server is stubbed to /bin/false: the session child times out
        # and duxdm returns to the re-login screen instead of hanging.
        expect_buffered(master, "logged out", label="re-login after failed X11",
                        timeout=20.0)
        check("password echo hidden after failed X11", wait_echo_off(master))

        # 5. ^C while entering the FULL login's password redraws a fresh
        #    login prompt (getty-like) — the classic trap: echo back on.
        send(master, b"\r")  # empty line: leave the re-login screen
        pending = b""; consumed = 0
        expect_buffered(master, "login:", label="full login for ^C test")
        send(master, USER.encode() + b"\r")
        expect_buffered(master, "password:", label="password prompt (^C test)")
        check("password echo off (^C test)", wait_echo_off(master))
        send(master, b"\x03")
        expect_buffered(master, "login:", label="fresh login after ^C")
        check("echo restored after ^C", wait_echo_on(master))

        # 5b. r at the login prompt restarts the login screen.
        send(master, b"r\r")
        expect_buffered(master, "login:", label="fresh login after r")

        # 5c. q at the login prompt quits duxdm and execs getty.
        send(master, b"q\r")
        expect_buffered(master, "GETTY-STARTED", label="q handed console to getty")
        _, status = os.waitpid(pid, 0)
        check("clean exit after q -> getty (code 0)",
              os.waitstatus_to_exitcode(status) == 0,
              extra=f"exit={os.waitstatus_to_exitcode(status)}")
        check("tty restored after q (echo back on)", wait_echo_on(master))

        # 6. SIGTERM (as from systemd) also exits cleanly with the tty restored.
        pid2, master2 = spawn()
        pending = b""; consumed = 0  # drop stale output; wait for duxdm #2 to be ready
        expect_buffered(master2, "login:", label="login prompt (sigterm test)")
        os.kill(pid2, 15)
        _, status = os.waitpid(pid2, 0)
        check("clean exit on SIGTERM", os.waitstatus_to_exitcode(status) == 0,
              extra=f"exit={os.waitstatus_to_exitcode(status)}")
        check("tty restored after SIGTERM", echo_state(master2))

        # 7. SIGTERM while a session is running must take the session down
        #    (no orphaned session processes — systemd stop must not leave
        #    them behind). The Sleeper session is a process-group leader;
        #    duxdm kills -pgid on the fatal signal.
        pid3, master3 = spawn()
        pending = b""; consumed = 0
        expect_buffered(master3, "login:", label="login prompt (orphan test)")
        send(master3, USER.encode() + b"\r")
        expect_buffered(master3, "password:", label="password prompt (orphan test)")
        send(master3, PW.encode() + b"\r")
        expect_buffered(master3, "choose a session", label="session menu (orphan test)")
        send(master3, b"1\r")  # entries: Sleeper, TestSession, UIDProbe, Broken X11
        expect_buffered(master3, "SLEEPER-STARTED", label="sleeper session started")
        os.kill(pid3, 15)
        _, status = os.waitpid(pid3, 0)
        check("clean exit on SIGTERM during a session",
              os.waitstatus_to_exitcode(status) == 0,
              extra=f"exit={os.waitstatus_to_exitcode(status)}")
        time.sleep(0.5)
        orphan = subprocess.run(
            ["pgrep", "-f", "sleep 300"],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        check("session killed with duxdm (no orphan)", orphan.returncode != 0)
    except AssertionError as e:
        print(f"ASSERTION: {e}")
        FAILURES.append("driver raised")
        try:
            os.kill(pid, 9)
        except (ProcessLookupError, PermissionError):
            pass
        try:
            _, _ = os.waitpid(pid, 0)
        except (ChildProcessError, ProcessLookupError):
            pass
    finally:
        try:
            os.close(master)
        except OSError:
            pass

    if FAILURES:
        print(f"\n{len(FAILURES)} failure(s): {', '.join(FAILURES)}")
        sys.exit(1)
    print("\nall e2e checks passed")


if __name__ == "__main__":
    main()
