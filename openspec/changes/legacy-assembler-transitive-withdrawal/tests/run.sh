#!/bin/sh
set -eu
SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
TMP_DIR=$(mktemp -d "${TMPDIR:-/tmp}/legacy-assembler-withdrawal.XXXXXX")
trap 'rm -rf "$TMP_DIR"' EXIT HUP INT TERM
python3 "$SCRIPT_DIR/make_fixture.py" "$TMP_DIR"
cp "$SCRIPT_DIR/host.rs" "$TMP_DIR/host.rs"
rustc --edition=2021 --test "$TMP_DIR/host.rs" -o "$TMP_DIR/host-tests"
"$TMP_DIR/host-tests" --test-threads=1
