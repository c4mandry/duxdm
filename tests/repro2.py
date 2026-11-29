#!/usr/bin/env python3
import os, pty, select, time, sys

BIN = os.path.abspath("target/release/duxdm")

def spawn():
    pid, master = pty.fork()
    if pid == 0:
        os.environ["DUXDM_XSERVER"] = "/bin/false"
        os.environ["DUXDM_GETTY"] = "/tmp/duxdm-test/fake-getty"
        os.environ["TERM"] = "linux"
        os.execv(BIN, [BIN])
    return pid, master

def drain(master, secs):
    buf = b""
    deadline = time.time() + secs
    while time.time() < deadline:
        r, _, _ = select.select([master], [], [], 0.2)
        if r:
            try:
                chunk = os.read(master, 65536)
            except OSError:
                chunk = b""
            if not chunk:
                print("EOF")
                break
            buf += chunk
    return buf

print("spawn 1")
pid, master = spawn()
time.sleep(1)
print("first output:", drain(master, 2))
os.kill(pid, 15)
print("sent TERM to", pid)
_, status = os.waitpid(pid, 0)
print("waitpid done, exit:", os.waitstatus_to_exitcode(status))

print("spawn 2")
pid2, master2 = spawn()
time.sleep(1)
print("second output:", drain(master2, 2))
os.kill(pid2, 15)
_, status2 = os.waitpid(pid2, 0)
print("waitpid2 done, exit:", os.waitstatus_to_exitcode(status2))
