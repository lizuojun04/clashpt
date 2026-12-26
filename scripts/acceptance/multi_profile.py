"""Exercise parallel Mihomo processes with isolated, local-only configurations."""

import json
import os
from pathlib import Path
import socket
import subprocess
import sys
import tempfile


def verify(binary, directory):
    env = dict(os.environ, CLASHPT_DATA_DIR=str(directory))

    def cli(*args, expect_failure=False):
        result = subprocess.run([binary, *args], env=env, text=True, capture_output=True, timeout=30)
        if bool(result.returncode) != expect_failure:
            raise RuntimeError(f"{args}: {result.stdout} {result.stderr}")
        return result.stderr if expect_failure else result.stdout

    def status(name):
        return json.loads(cli("status", name, "--json"))

    def handshake(port):
        with socket.create_connection(("127.0.0.1", port), timeout=2) as client:
            client.sendall(b"\x05\x01\x00")
            assert client.recv(2, socket.MSG_WAITALL) == b"\x05\x00"

    config = directory / "config.yaml"
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        first = sock.getsockname()[1]
    config.write_text(f'mixed-port: {first}\nrules: ["MATCH,REJECT"]\n')

    try:
        for name in ["A", "B"]:
            cli("profile", "import", str(config), "--name", name)
        cli("start", "--all")
        profiles = json.loads(cli("status", "--json"))
        assert len(profiles) == 2 and all(p["running"] for p in profiles)
        a, b = [profile["mixed_port"] for profile in profiles]
        assert a != b
        handshake(a)
        handshake(b)
        sockets = [Path(status(n)["controller"].removeprefix("unix://")) for n in ["A", "B"]]
        assert sockets[0] != sockets[1] and all(path.is_socket() for path in sockets)
        cli("profile", "port", "B", str(a), expect_failure=True)
        handshake(b)
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = str(sock.getsockname()[1])
            cli("profile", "port", "B", port, expect_failure=True)
        cli("profile", "port", "B", port)
        cli("profile", "import", str(config), "--name", "B")
        assert cli("profile", "port", "B").strip() == port
        handshake(int(port))
        cli("stop", "B")
        assert not sockets[1].exists() and sockets[0].is_socket()
        handshake(a)
        cli("start", "B")
        cli("uninstall-runtime")
        assert not any(path.exists() for path in sockets)
        assert config.is_file()
    finally:
        cli("stop", "--all")


if __name__ == "__main__":
    release = Path(__file__).resolve().parents[2] / "target/release/clashpt"
    with tempfile.TemporaryDirectory() as directory:
        verify(sys.argv[1] if len(sys.argv) > 1 else release, Path(directory))
    print("Parallel profiles and socket cleanup passed")
