# Optional Tor client

## Linux and macOS

Install Tor through a trusted system package manager. Flames looks for `/usr/bin/tor`, `/opt/homebrew/bin/tor` or `/usr/local/bin/tor`. Set `FLAMES_TOR_BIN` to an absolute executable path to override this. The binary must not be world-writable. Flames launches its own client with a separate data folder, verifies the exit and does not fall back to direct access. Unix builds rely on the installed package rather than the Windows checksum.

## Windows x64

Flames uses the Tor Project's unmodified x64 Windows client from [Tor Expert Bundle 16.0.4](https://dist.torproject.org/torbrowser/16.0.4/tor-expert-bundle-windows-x86_64-16.0.4.tar.gz), released with Tor 0.4.9.18. No Tor Browser installation is needed. This directory contains the standalone program and upstream notices in `docs`. The client starts on request only. Remove this directory to disable the bundled runtime.

The [detached archive signature](https://dist.torproject.org/torbrowser/16.0.4/tor-expert-bundle-windows-x86_64-16.0.4.tar.gz.asc) was verified with GnuPG using the Tor Browser Developers primary key fingerprint `EF6E286DDA85EA2A4BA7DE684E2C6E8793298290`. See the [official signature instructions](https://support.torproject.org/tor-browser/getting-started/verifying-tor-browser/).

- Archive SHA-256 is `a604c095282582fb7a466a47c945715f0ea148cbe8bbfe71a070970c702dbbd9`.
- Executable SHA-256 is `67a4e82af0ff88e04d0cda06d185ce9f140001f182d485295f6e0442925abf43`.

For an update, check the [Tor Project download page](https://download.torproject.org/tor/), verify the new signature, update the binary and notices, and update the pinned digest in `src/tor.rs` before rebuilding. No automatic updater is included. Review the upstream notices and [source releases](https://dist.torproject.org/) before redistributing the optional client.

The Tor data directory is inside the selected Flames home under `tor-client`. The access route is separate from the direct and WireGuard indexes. A failed or unavailable Tor connection never instructs Flames to retry via direct HTTP. Normal HTTPS content rules and publisher rate controls still apply. Tor routes only the selected Flames requests. Your LLM client and other applications continue to use their own connections.
