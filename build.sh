#!/bin/sh
set -eu
cd "$(dirname "$0")"
case "$(uname -s)" in
  Darwin|Linux) ;;
  *) echo "Use build.ps1 on Windows." >&2; exit 1 ;;
esac
sep=$(printf '\037')
if [ -n "${CARGO_ENCODED_RUSTFLAGS:-}" ]; then
  flags="$CARGO_ENCODED_RUSTFLAGS$sep"
elif [ -n "${RUSTFLAGS:-}" ]; then
  flags="$(printf '%s' "$RUSTFLAGS" | tr ' ' '\037')$sep"
else
  flags=""
fi
export CARGO_ENCODED_RUSTFLAGS="${flags}--remap-path-prefix=$HOME=/home/builder${sep}--remap-path-prefix=$PWD=/flames"
cargo build --release --locked
cargo test --release --locked
install -m 755 "${CARGO_TARGET_DIR:-target}/release/flames" ./flames
./flames --version
