#!/usr/bin/env python3
"""Take a QMP screendump and convert to PNG.

Usage: qmp_screendump.py SOCKET OUT_PREFIX
Writes OUT_PREFIX.ppm and OUT_PREFIX.png
"""
import json
import socket
import subprocess
import sys

sock_path, prefix = sys.argv[1], sys.argv[2]
s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
s.connect(sock_path)
s.settimeout(5)
s.recv(65536)
s.sendall(json.dumps({"execute": "qmp_capabilities"}).encode() + b"\n")
s.recv(65536)
s.sendall(
    json.dumps({"execute": "screendump", "arguments": {"filename": prefix + ".ppm"}}).encode()
    + b"\n"
)
s.recv(65536)
subprocess.run(["sudo", "chown", str(__import__("os").getuid()), prefix + ".ppm"], check=False)
subprocess.run(["convert", prefix + ".ppm", prefix + ".png"], check=True)
print(f"wrote {prefix}.png")
