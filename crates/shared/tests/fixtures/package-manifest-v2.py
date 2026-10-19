#!/usr/bin/env python3
"""Independent wire fixture, not real ELF, object hashes or verified provenance."""
from pathlib import Path
import struct

ROOT = Path(__file__).resolve().parent
OUT = ROOT / "package-manifest-v2.bin"

def u16(v): return struct.pack("<H", v)
def u32(v): return struct.pack("<I", v)
def u64(v): return struct.pack("<Q", v)
def fixed_text(s, n):
    b = s.encode("ascii")
    assert 1 <= len(b) <= n
    return b + bytes(n - len(b))

def obj(path, kind, length, digest):
    b = u16(len(path.encode())) + u16(kind) + u32(0) + u64(length)
    return b + bytes([digest]) * 32 + fixed_text(path, 256)

def executable():
    return (u32(0) + bytes([1, 3]) + u16(0) + bytes([0x55]) * 32 +
            u64(0) + bytes([0x66]) * 16 + u32(25) + u16(1) + u16(2) +
            bytes([0x77]) * 16 + bytes([0x88]) * 32 + bytes([0x99]) * 32 +
            bytes([0xaa]) * 32 + u64(1) + u64(1) + u64(0))

def entry():
    return u16(4) + u16(0) + u32(3) + u64(1) + bytes([0x77]) * 16 + bytes([0xbb]) * 32 + fixed_text("main", 64)

def export(name, kind, mask, digest):
    return u16(len(name.encode())) + bytes([kind]) + bytes(5) + u64(mask) + bytes(24) + bytes([digest]) * 32 + fixed_text(name, 64)

def provided():
    return u64(0x0102030405060708) + u64(9) + u32(3) + u32(1) + u32(0) + u32(0) + bytes([0xdd]) * 32

def state():
    return bytes([1, 1]) + u16(0) + u32(4) + u32(0) + u32(0)

def alias():
    return u32(1) + u16(7) + u16(0) + fixed_text("runtime", 64)

def content_requirement():
    b = bytearray((ROOT / "package-content-requirements-v1.bin").read_bytes()[:184])
    b[12:16] = u32(184)
    b[16:20] = u32(1)
    return bytes(b)

def service_requirement():
    b = bytearray((ROOT / "package-service-requirements-v1.bin").read_bytes()[:80])
    b[12:16] = u32(80)
    b[16:20] = u32(1)
    return bytes(b)

def build():
    tables = [
        b"".join((obj("bin/app", 3, 17, 0x11), obj("contracts/echo", 6, 1081, 0x22),
                  obj("data/text", 1, 9, 0x33), obj("entry/contract", 2, 192, 0x55),
                  obj("state/schema", 8, 15, 0x44))),
        executable(), entry(),
        export("code", 1, 1, 0x99) + export("data", 2, 4, 0xcc),
        provided(), state(), alias(), content_requirement(), service_requirement(),
    ]
    counts = [5, 1, 1, 2, 1, 1, 1]
    header = (b"SOSPKG02" + u16(2) + u16(128) + u32(2672) + bytes([0xee]) * 32 +
              u32(1) + u32(2) + u32(3) + u32(0) +
              b"".join(u16(x) for x in counts) + u16(0) + u32(184) + u32(80) + bytes(40))
    out = header + b"".join(tables)
    assert len(header) == 128 and len(out) == 2672
    assert [len(tables[i]) for i in range(7)] == [1520, 208, 128, 272, 64, 16, 72]
    return out

if __name__ == "__main__":
    data = build()
    OUT.write_bytes(data)
    print(f"{OUT}: {len(data)} bytes")
