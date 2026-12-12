"""Probe: does `ukma --mcp --index-cwd <root>` bind the derived HTTP port?

Keeps the child's stdin open (a pipe that is never written to and never
closed while this process lives) — exactly like the plugin's ProcessBuilder
default — and reads stderr line by line.
"""
import os
import socket
import subprocess
import sys
import threading
import time


def fnv1a_32(path: str) -> int:
    h = 2166136261
    for b in path.encode("utf-8"):
        h ^= b
        h = (h * 16777619) & 0xFFFFFFFF
    return 20000 + (h % 10000)


root = sys.argv[1] if len(sys.argv) > 1 else r"e:\memory\UKMA"
binary = sys.argv[2] if len(sys.argv) > 2 else "ukma"
port = fnv1a_32(root)
print("expected port:", port, "binary:", binary, flush=True)

child = subprocess.Popen(
    [binary, "--mcp", "--index-cwd", root],
    stdin=subprocess.PIPE,  # open, never written, never closed here
    stdout=subprocess.DEVNULL,
    stderr=subprocess.PIPE,
)

lines = []
stop = threading.Event()


def reader():
    for raw in child.stderr:
        line = raw.decode(errors="replace").rstrip()
        lines.append(line)
        print("[stderr] " + line, flush=True)
        if stop.is_set():
            return


t = threading.Thread(target=reader, daemon=True)
t.start()

deadline = time.time() + 180
bound_at = None
while time.time() < deadline:
    if bound_at is None:
        with socket.socket() as s:
            s.settimeout(1)
            try:
                s.connect(("127.0.0.1", port))
                bound_at = time.time()
                print(f">>> port {port} is BOUND at t={time.time() - 0:.1f}s", flush=True)
            except OSError:
                pass
    if child.poll() is not None:
        print(f">>> child EXITED with code {child.returncode}", flush=True)
        break
    time.sleep(1)

print("--- stderr lines seen ---")
for line in lines:
    print(line)
print("--- checking for http line ---")
http_line = [l for l in lines if "http" in l.lower()]
print(http_line if http_line else "NO http status line was ever printed")

stop.set()
child.kill()
child.wait(timeout=10)
