#!/usr/bin/env python3
"""Minimal pty driver: login as duxdmtest, pick the UIDProbe session,
and report which uid the session ran as."""
import fcntl
import os
import pty
import select
import struct
import sys
import termios
import time

BIN = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "target", "release", "duxdm")
USER = "duxdmtest"
PW = "duxdmtest123"


def main():
    pid, master = pty.fork()
    if pid == 0:
        os.environ["DUXDM_WAYLAND_SESSIONS"] = "/tmp/duxdm-test/wayland-sessions"
        os.environ["DUXDM_XSESSIONS"] = "/tmp/duxdm-test/xsessions"
        os.environ["TERM"] = "linux"
        os.environ["DUXDM_XSERVER"] = "/bin/false"
        os.environ["DUXDM_GETTY"] = "/tmp/duxdm-test/fake-getty"
        os.execv(BIN, [BIN])
    fcntl.ioctl(master, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 80, 0, 0))
    buf = b""

    def expect(needle, timeout=12.0):
        nonlocal buf
        deadline = time.time() + timeout
        while needle.encode() not in buf:
            if time.time() > deadline:
                print(f"TIMEOUT waiting for {needle!r}; got: {buf!r}")
                os.kill(pid, 9)
                sys.exit(1)
            r, _, _ = select.select([master], [], [], 0.2)
            if r:
                try:
                    buf += os.read(master, 65536)
                except OSError:
                    pass

    expect("login:")
    os.write(master, (USER + "\r").encode())
    expect("password:")
    os.write(master, (PW + "\r").encode())
    expect("choose a session")
    # Entries sorted: 1 Sleeper, 2 TestSession, 3 UIDProbe, 4 Broken X11
    os.write(master, b"3\r")
    expect("UID-IS-", timeout=15.0)
    expect("login:", timeout=15.0)  # session ended, back at login
    print("SESSION OUTPUT SNIPPET:")
    for line in buf.decode(errors="replace").splitlines():
        if "UID-IS" in line or "HOME-IS" in line:
            print("  ", line)
    os.write(master, b"q\r")
    try:
        os.waitpid(pid, 0)
    except Exception:
        pass
    print("done")


if __name__ == "__main__":
    main()
