#!/usr/bin/env python3
"""Independent wire fixture, not package provenance or a verified executable."""
from pathlib import Path
import struct

ROOT = Path(__file__).resolve().parent
OUT = ROOT / "interface-contract-v1.bin"


def u16(value):
    return struct.pack("<H", value)


def u32(value):
    return struct.pack("<I", value)


def u64(value):
    return struct.pack("<Q", value)


PROTOCOL = [
    "word0: unsigned 64-bit echo value.\n",
    "Success returns word0 unchanged and word1 zero; no attachments.\n",
    "0=Success; 1=InvalidRequest returns two zero words.\n",
    "One operation unit denotes one echo request; deployment chooses the budget.\n",
    "The caller supplies an effective deadline; no effect after terminal.\n",
    "Cancel may suppress delivery; this operation has no external effects.\n",
    "Idempotent; retry uses a new invocation and echoes its own value.\n",
    "none\n",
    "Endpoint Start for operation 7; this declaration grants no rights.\n",
    "Generic IPC terminal metadata only; never record payload values.\n",
]


def build():
    operation = (
        u32(7)
        + bytes([1, 0, 0, 0])  # Invoke, Own, NoBulk, reserved
        + bytes([1, 1, 0, 0, 0, 2, 2, 0, 0])
        + bytes(7)
        + bytes(8 * 24 * 2)
    )
    protocol = b"".join(u32(len(field.encode("ascii"))) + field.encode("ascii") for field in PROTOCOL)
    header = (
        b"SOSIFC01"
        + u16(1)
        + u16(64)
        + u32(64 + 408 + len(protocol))
        + u64(0x0102030405060708)
        + u64(9)
        + u32(3)
        + u32(17)  # Native kernel ABI revision, independent literal
        + u16(1)
        + u16(408)
        + u32(len(protocol))
        + bytes(16)
    )
    result = header + operation + protocol
    assert len(header) == 64
    assert len(operation) == 408
    assert len(protocol) == 609
    assert len(result) == 1081
    return result


if __name__ == "__main__":
    data = build()
    OUT.write_bytes(data)
    print(f"{OUT}: {len(data)} bytes")
