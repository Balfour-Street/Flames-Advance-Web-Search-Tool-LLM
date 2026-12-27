"""Exercise the installed wheel, optionally against a separate trusted FLAMES_EXE."""
from pathlib import Path
from tempfile import TemporaryDirectory
import socket
from flames_search import Flames, FlamesError

with TemporaryDirectory() as folder:
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    engine = Flames(home=Path(folder) / "index", port=port)
    assert not engine.search("Python", mode="instant")["results"]
    live = engine.search("Python release", urls=["https://www.python.org/downloads/"],
                         domains=["python.org"], limit=2)
    assert live["results"] and live["safety"]["untrusted_web_content"]
    for item in live["results"]:
        proof = engine.evidence(item["evidence_id"])
        assert proof["text"] == item["text"] and proof["url"] == item["url"]
    assert engine.search("Python release", mode="instant")["results"]
    assert engine.search("https://www.python.org/downloads/", mode="instant")["preview"]
    assert engine.search("--offline", mode="instant")["safety"]["untrusted_web_content"]
    try:
        engine.search("https://localhost/")
    except FlamesError:
        pass
    else:
        raise AssertionError("Local address accepted")
    print("PASS: live, offline, preview, evidence, argument handling and local network guard")
