"""Small, dependency-free client for the local Flames executable."""
from __future__ import annotations

import json
import os
from pathlib import Path
import re
import subprocess
import sys
from typing import Iterable


class FlamesError(RuntimeError):
    """The local engine failed or returned invalid output."""


def executable() -> Path:
    """Resolve a trusted, explicit installation without searching the working directory."""
    configured = os.getenv("FLAMES_EXE")
    package = Path(__file__).resolve().parent
    if configured:
        return Path(configured).expanduser().resolve()
    name = "flames.exe" if os.name=="nt" else "flames"
    bundled = package / name
    if bundled.is_file():
        return bundled
    if (package.parent.parent / "Cargo.toml").is_file():
        return package.parent.parent / name
    return bundled


class Flames:
    """Launch one bounded CLI request at a time. Reuse a home to retain citations."""

    def __init__(self, exe=None, *, home=None, port=8765, timeout=240,
                 tor=False, country=None):
        self.exe = Path(exe).expanduser().resolve() if exe else executable()
        if not self.exe.is_file():
            raise FileNotFoundError("Install the matching native wheel or set FLAMES_EXE to the engine")
        if not 1 <= port <= 65535 or timeout <= 0:
            raise ValueError("Invalid port or timeout")
        if country is not None and (tor or not re.fullmatch("[A-Za-z]{2}", country)):
            raise ValueError("Choose Tor or one two-letter VPN region")
        self._base = [str(self.exe), "--port", str(port)]
        if home is not None:
            self._base += ["--home", str(Path(home).expanduser().resolve())]
        self._route = ["--tor"] if tor else (["--country", country.upper()] if country else [])
        self.timeout = timeout

    def _request(self, *args):
        try:
            proc = subprocess.run([*self._base, *args], stdin=subprocess.DEVNULL,
                                  capture_output=True, timeout=self.timeout, shell=False)
        except subprocess.TimeoutExpired as exc:
            raise FlamesError("Flames request timed out") from exc
        if proc.returncode:
            raise FlamesError(proc.stderr.decode("utf-8", "replace").strip() or "Flames exited with an error")
        try:
            response = json.loads(proc.stdout)
        except (ValueError, UnicodeError) as exc:
            raise FlamesError("Expected a JSON response from Flames") from exc
        if not isinstance(response, dict) or response.get("safety", {}).get("untrusted_web_content") is not True:
            raise FlamesError("Expected protected evidence from Flames 0.3 or newer")
        return response

    def search(self, query: str, *, urls: Iterable[str] = (), domains: Iterable[str] = (),
               mode="live", limit=5, max_age_seconds=0, as_of=None) -> dict:
        """Return ranked results. A bare HTTPS address previews one page."""
        if mode not in ("live", "instant", "deep_research") or not query.strip():
            raise ValueError("Provide a query and a supported mode")
        if not 1 <= limit <= 100 or max_age_seconds < 0:
            raise ValueError("Use limit 1–100 and a nonnegative max_age_seconds")
        args = ["search", "--mode", mode, "--limit", str(limit),
                "--max-age-seconds", str(max_age_seconds), *self._route]
        for option, values in (("--url", urls), ("--domain", domains)):
            if isinstance(values, str):
                values = (values,)
            args.extend(f"{option}={value}" for value in values)
        if as_of is not None:
            if mode != "instant":
                raise ValueError("as_of requires instant mode")
            args.append(f"--as-of={as_of}")
        return self._request(*args, "--", query)

    def evidence(self, evidence_id: str) -> dict:
        """Read a retained passage and its neighbours by returned ID."""
        if not re.fullmatch(r"[0-9a-f]{64}:[0-9]+", evidence_id):
            raise ValueError("Use the full evidence_id from a result")
        return self._request("evidence", evidence_id)


def mcp():
    """Console entry point with stdio reserved for the MCP transport."""
    engine = executable()
    if not engine.is_file():
        sys.exit("Set FLAMES_EXE or install the matching native wheel")
    return subprocess.call([str(engine), "mcp", *sys.argv[1:]], shell=False)
