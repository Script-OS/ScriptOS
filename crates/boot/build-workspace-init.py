"""Build the read-only A/B Shell initialization image."""

import struct
import sys
from pathlib import Path

SCRIPT_MAX = 48640  # VFS whole-file limit (FS_CONTENT_MAX)


def read_script(path):
    try:
        with path.open("rb") as source:
            data = source.read(SCRIPT_MAX + 1)
    except FileNotFoundError:
        return b""
    if len(data) > SCRIPT_MAX:
        raise SystemExit(f"{path}: initialization script exceeds {SCRIPT_MAX} bytes")
    if b"\0" in data:
        raise SystemExit(f"{path}: initialization script contains NUL")
    try:
        data.decode("utf-8")
    except UnicodeDecodeError as error:
        raise SystemExit(f"{path}: invalid UTF-8 at byte {error.start}")
    return data


def main():
    output, directory = sys.argv[1:]
    if directory:
        root = Path(directory)
        if not root.is_dir():
            raise SystemExit(f"{root}: initialization template directory does not exist")
        a = read_script(root / "0.sos")
        b = read_script(root / "1.sos")
    else:
        a = b = b""
    Path(output).write_bytes(struct.pack("<II", len(a), len(b)) + a + b)


if __name__ == "__main__":
    main()
