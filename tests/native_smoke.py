"""Exercise a real native installation without changing the owner's data."""
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import sys
from tempfile import TemporaryDirectory

from flames_search import Flames, executable

with TemporaryDirectory() as tmp:
    root = Path(tmp)
    environment = dict(os.environ, HOME=str(root), LOCALAPPDATA=str(root),
                       XDG_DATA_HOME=str(root / "User data"))
    binary = executable()
    assert os.access(binary, os.X_OK)
    info = json.loads(subprocess.check_output([binary, "init"], env=environment))
    expected = (root if sys.platform=="win32" else root/"Library/Application Support"
                if sys.platform=="darwin" else root/"User data") / "Flames"
    assert Path(info["home"]).resolve() == expected.resolve(), info["home"]
    if os.name=="posix":
        assert expected.stat().st_mode & 0o077 == 0
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port=sock.getsockname()[1]
    engine = Flames(home=expected, port=port)
    assert not engine.search("Python", mode="instant")["results"]
    call = {"id":1, "jsonrpc":"2.0", "method":"initialize", "params":{"protocolVersion":"2025-11-25"}}
    request = json.dumps(call) + "\n"
    request += json.dumps(dict(call, id=2, method="tools/list", params={})) + "\n"
    request += json.dumps(dict(call, id=3, method="tools/call", params=dict(name="web_search",
                          arguments=dict(queries=["Python"], mode="instant")))) + "\n"
    mcp=shutil.which("flames-mcp")
    assert mcp
    response = subprocess.run([mcp,"--home",str(expected),"--port",str(port),"--offline"],
                              env=environment, input=request, capture_output=True, check=True,
                              timeout=35, encoding="utf-8")
    messages = [json.loads(s)["result"] for s in response.stdout.splitlines()]
    assert messages[0]["serverInfo"]["name"]=="flames"
    assert len(messages[1]["tools"])==8
    assert not messages[2]["isError"] and not json.loads(messages[2]["content"][0]["text"])["results"]
    print("PASS: installed binary, native home, offline SDK, MCP startup, tools and search")
