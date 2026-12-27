#!/bin/sh
set -eu
base=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
envdir=${FLAMES_VENV:-"$base/../.venv"}
if [ -x "$envdir/bin/python" ]; then
  python="$envdir/bin/python"
elif [ -z "${FLAMES_VENV:-}" ] && [ -n "${VIRTUAL_ENV:-}" ]; then
  python="$VIRTUAL_ENV/bin/python"
else
  echo "Create .venv and install local_llm/requirements.txt, or set FLAMES_VENV." >&2
  exit 1
fi
exec "$python" -X utf8 -u "$base/ask.py" "$@"
