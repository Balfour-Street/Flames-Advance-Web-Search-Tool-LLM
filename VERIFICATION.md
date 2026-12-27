# Verification · Flames 0.4.0

27 December 2026

| Platform | Checks completed |
|---|---|
| Windows x64 | Six Rust unit tests, Python installation, live and offline retrieval, REST, MCP, citation checks and a Tor search |
| Linux x86-64 | Built on Debian 12 in Docker. Six Rust unit tests, installed wheel, MCP startup, live and offline SDK searches, preview and evidence retrieval. The shell launcher started and displayed its help. |
| macOS | Rust compiler checks including tests for both `aarch64-apple-darwin` and `x86_64-apple-darwin`. These checks do not link or run the application. Native builds and runtime tests remain unverified. |

On Windows, the launcher listed six installed Ollama chat models, rejected an invalid number, selected a model and switched to another at the prompt. A live question with one model produced a search, two passages and one verified source lookup. The trace audit confirmed that the reviewer received no tools. This verifies the citation lookup only. Model accuracy, every installed model and the answer-only fallback have not been independently verified. WireGuard country selection requires an enrolled exit for a live test.

The SHA-256 digests below identify the uncompressed engines. For downloads use the release checksums.

```text
845e15bd5db8c4d803f230dfda4d5f45426c7f3a9e477e8eb1dac1c14e261a9f  flames.exe
a872fb8e082c7dcd08911b867c539c16da23aaf353c5f33bdc5cfbfc1d710a21  flames
```

## Previous build · Flames 0.3.3

Windows x64 · 27 December 2026

The release engine SHA-256 is 982F28958EB18A3F5A81C715545E3B3EACF7BBD1AF6F9115DBD81AD8DCE0EDD9.

Six Rust tests passed. The personal-use wheel installed offline and passed live, offline, citation, preview and argument tests. Live publisher searches had partial coverage. REST authentication, MCP, evidence retrieval, pagination and offline restart passed. The wheel includes the Flames Personal Use License 1.0. The last live Tor test was on 0.3.2. Transport code is unchanged.

## Previous build · Flames 0.3.2

Windows x64 · 27 December 2026

The release engine SHA-256 is C614AE767650CD587A31929A33911017591FF4721898F634684925D2C110C711.

The Balfour Street build passed all six Rust unit tests and the installed Python wheel tests for live and offline retrieval, page preview, citations and argument handling. The REST and MCP suite verified authentication, pagination, offline restart and source checks. Two live search batches checked 11 and four documents respectively. Tor exit verification and the separate index test passed using two public Python pages. WireGuard country selection still requires an enrolled exit for a live test.

## Previous build · Flames 0.3.1

Windows x64 · 27 December 2026

The release engine SHA-256 is 7E7E80A449E270589C329951075918C214F4182E201C7CC2939BF303792EFA5F.

| Test | Observed outcome |
|---|---|
| Locked release build | Six unit tests passed. Remapped local build paths and checked the executable for user directory strings. |
| Direct, REST and MCP | Python and Debian publisher tests checked 11 documents, then four more in a second batch. Read-only limits, pagination, stored evidence, offline restart and network policy passed. |
| Tor | Exit verification passed. Two public Python pages loaded in 12.55 and 1.47 seconds. The direct offline index did not see those pages. |
| Python wheel | Installed offline into a new Windows virtual environment. Live and offline searches, citation checks, preview, argument handling and local URL rejection passed. The sample research script returned five Debian records. The installed MCP launcher negotiated protocol 2025-11-25. |
| Documentation sample | Saved the real CLI response from a separate Python search in examples/search.json. The site denied one linked page, so coverage was partial. |

These observations are individual runs. They do not guarantee speed, anonymity, completeness or immunity to malicious content. No active country-specific VPN exit was available.

## Earlier integration checks · 0.3.0

Windows x64, 27 December 2026. The release executable SHA-256 is `A8A733C90EE52C9B1A862B2D39137592D03B36C077408D8CF7BAB07464834214`.

| Check | Observed outcome |
|---|---|
| Release build | Locked Rust build. Six unit tests passed, including hidden links and text, network policy, nested filtering, ordinary advice and negated warnings. |
| Live public web | The Python and Debian integration test retrieved 11 documents in 5.20 seconds. A second batch retrieved four. REST authentication, read-only limits, MCP, protected evidence, pagination, citation lookup and offline restart passed. |
| Live Tor | Tor Project exit verification passed. Two Python pages loaded in 9.81 and 1.34 seconds. Offline retrieval remained separate from direct mode. |
| Regional safety | Unknown exits were rejected by the service and by the local LLM host. No enrolled WireGuard gateway was available to test real country selection. |
| Prompt-injection examples | Started at the [OWASP prevention guidance](https://cheatsheetseries.owasp.org/cheatsheets/LLM_Prompt_Injection_Prevention_Cheat_Sheet.html) with related links enabled. Of 60 results in a subsequent offline query, nine text fields were withheld. A flagged passage remained withheld on direct citation lookup. These were educational examples. The count is not an accuracy or attack detection rate. |
| Local LLM | The protected 0.3 integration run with `a local 9B model` took 214.1 seconds. The planner chose `latest oil prices news`. Flames checked nine documents with partial coverage and sent three passages to a tool-free review. Three local citation checks passed. The final build also refines warning detection and counts retries against the search budget. |

To audit an actual successful run, pass its `trace.jsonl` path to `python -B tests/check_local_llm.py` in your virtual environment. This checks prohibited call arguments, planner feedback types, the absence of tools during review, the subsequent MCP call names and terminal session state. Traces are private and excluded from the distribution.
