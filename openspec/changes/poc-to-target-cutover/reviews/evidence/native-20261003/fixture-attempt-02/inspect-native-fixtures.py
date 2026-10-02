#!/usr/bin/env python3
"""Read-only ELF64 fixture byte inventory; deliberately independent of sections."""
import hashlib
import json
import struct
import sys
from pathlib import Path

ROOT = Path('/Users/lordcasser/workspace/projects/ScriptOS')
FIXTURES = [
    ROOT / 'crates/packaging/tests/fixtures/native-content',
    ROOT / 'crates/packaging/tests/fixtures/native-closure',
]
TARGET_ELF = ROOT / 'crates/packaging/tests/fixtures/native-closure/e.elf'
VERNEED_ELFS = [
    ROOT / 'crates/packaging/tests/fixtures/native-closure/e.elf',
    ROOT / 'crates/packaging/tests/fixtures/native-closure/e-no-sections.elf',
]
OWNER = b'ScriptOS\0'
ABI_TYPE = 1
ABI_MAGIC = b'SOSNABI1'


def u16(b, o): return struct.unpack_from('<H', b, o)[0]
def u32(b, o): return struct.unpack_from('<I', b, o)[0]
def u64(b, o): return struct.unpack_from('<Q', b, o)[0]


def parse_elf(path):
    raw = path.read_bytes()
    if raw[:6] != b'\x7fELF\x02\x01':
        raise ValueError('not ELF64 little-endian')
    phoff, phentsize, phnum = u64(raw, 32), u16(raw, 54), u16(raw, 56)
    if phentsize != 56 or phoff + phentsize * phnum > len(raw):
        raise ValueError('invalid program-header table bounds/entry size')
    phdrs = []
    for i in range(phnum):
        off = phoff + i * phentsize
        p_type, flags = struct.unpack_from('<II', raw, off)
        poff, vaddr, _, filesz, memsz, align = struct.unpack_from('<QQQQQQ', raw, off + 8)
        if poff + filesz > len(raw):
            raise ValueError(f'program header {i} file range exceeds input')
        phdrs.append({'index': i, 'type': p_type, 'flags': flags, 'offset': poff,
                      'vaddr': vaddr, 'filesz': filesz, 'memsz': memsz, 'align': align})
    return raw, phdrs


def va_to_file(phdrs, va, size):
    found = []
    for p in phdrs:
        if p['type'] == 1 and va >= p['vaddr'] and va + size <= p['vaddr'] + p['filesz']:
            found.append(p['offset'] + va - p['vaddr'])
    if len(found) != 1:
        raise ValueError(f'VA range {va:#x}+{size} has {len(found)} file-backed PT_LOAD mappings')
    return found[0]


def dynamic_tags(raw, phdrs):
    entries = [p for p in phdrs if p['type'] == 2]
    if len(entries) != 1:
        raise ValueError(f'expected one PT_DYNAMIC; found {len(entries)}')
    p = entries[0]
    if p['filesz'] % 16:
        raise ValueError('PT_DYNAMIC size is not a multiple of 16')
    mapped = va_to_file(phdrs, p['vaddr'], p['filesz'])
    if mapped != p['offset']:
        raise ValueError('PT_DYNAMIC VA/file-offset mapping disagrees')
    tags = {}
    for off in range(p['offset'], p['offset'] + p['filesz'], 16):
        tag, val = struct.unpack_from('<QQ', raw, off)
        if tag == 0:
            break
        tags.setdefault(tag, []).append(val)
    return tags


def verneed_layout(raw, phdrs):
    tags = dynamic_tags(raw, phdrs)
    verneed = tags.get(0x6ffffffe, [])
    count = tags.get(0x6fffffff, [])
    if len(verneed) != 1 or len(count) != 1:
        raise ValueError(f'DT_VERNEED/DT_VERNEEDNUM cardinality is {len(verneed)}/{len(count)}')
    address, n = verneed[0], count[0]
    records = []
    spans = []
    va = address
    for i in range(n):
        if i and records[-1]['vn_next'] == 0:
            raise ValueError('vn_next terminated before declared header count')
        if i:
            va = records[-1]['va'] + records[-1]['vn_next']
        at = va_to_file(phdrs, va, 16)
        if at < 0 or at + 16 > len(raw):
            raise ValueError('Verneed header exceeds file')
        ver, aux_count, nameoff, aux, nxt = struct.unpack_from('<HHIII', raw, at)
        header = {'label': f'H{i}', 'file_offset': at, 'va': va, 'range_bytes': [at, at + 16],
                  'vn_version': ver, 'vn_cnt': aux_count, 'vn_file_offset': nameoff,
                  'vn_aux': aux, 'vn_next': nxt}
        records.append(header)
        spans.append((at, at + 16, f'H{i}'))
        aux_va = va + aux
        auxes = []
        for j in range(aux_count):
            if j:
                prev = auxes[-1]['vna_next']
                if prev == 0:
                    raise ValueError(f'{header["label"]} Vernaux chain ended early')
                aux_va += prev
            aux_file = va_to_file(phdrs, aux_va, 16)
            if aux_file < 0 or aux_file + 16 > len(raw):
                raise ValueError('Vernaux header exceeds file')
            h, flags, other, name, nextoff = struct.unpack_from('<IHHII', raw, aux_file)
            label = f'A{i}.{j}'
            auxes.append({'label': label, 'file_offset': aux_file, 'va': aux_va,
                          'range_bytes': [aux_file, aux_file + 16], 'vna_hash': h,
                          'vna_flags': flags, 'vna_other': other, 'vna_name_offset': name,
                          'vna_next': nextoff})
            spans.append((aux_file, aux_file + 16, label))
        header['vernaux'] = auxes
    ordered = sorted(spans)
    disjoint = all(ordered[i][1] <= ordered[i + 1][0] for i in range(len(ordered) - 1))
    return {'dt_verneed_va': address, 'dt_verneed_file_offset': va_to_file(phdrs, address, 16),
            'dt_verneednum': n, 'records': records,
            'layout_labels': [s[2] for s in sorted(spans)], 'all_ranges_disjoint': disjoint,
            'ranges': [{'label': label, 'file_start': start, 'file_end_exclusive': end}
                       for start, end, label in ordered]}


def abi_notes(path):
    raw, phdrs = parse_elf(path)
    found = []
    for p in phdrs:
        if p['type'] != 4:
            continue
        cursor, end = p['offset'], p['offset'] + p['filesz']
        while cursor < end:
            if end - cursor < 12:
                raise ValueError('short PT_NOTE header')
            namesz, descsz, typ = struct.unpack_from('<III', raw, cursor)
            name_start = cursor + 12
            name_end = name_start + namesz
            desc_start = (name_end + 3) & ~3
            desc_end = desc_start + descsz
            nxt = (desc_end + 3) & ~3
            if nxt > end:
                raise ValueError('PT_NOTE record exceeds segment')
            name = raw[name_start:name_end]
            desc = raw[desc_start:desc_end]
            if name == OWNER and typ == ABI_TYPE:
                found.append({'note_file_offset': cursor, 'descriptor_file_offset': desc_start,
                              'owner_hex': name.hex(), 'type': typ, 'descriptor_length': descsz,
                              'magic_ascii': desc[:8].decode('ascii', 'replace') if len(desc) >= 8 else None,
                              'kernel_abi_offset72_u32le': u32(desc, 72) if len(desc) >= 76 else None,
                              'trap_abi_offset76_u16le': u16(desc, 76) if len(desc) >= 78 else None,
                              'startup_abi_offset78_u16le': u16(desc, 78) if len(desc) >= 80 else None,
                              'native_abi_id_56_72_hex': desc[56:72].hex() if len(desc) >= 72 else None,
                              'magic_matches_SOSNABI1': len(desc) >= 8 and desc[:8] == ABI_MAGIC,
                              'length_is_256': descsz == 256})
            cursor = nxt
    return found


def main():
    paths = sorted(path for directory in FIXTURES for path in directory.rglob('*.elf'))
    result = {'root': str(ROOT), 'parser': 'ELF64 little-endian program headers only; no section headers',
              'verneed_fixtures': [],
              'native_abi_notes': [], 'errors': []}
    for path in VERNEED_ELFS:
        item = {'file': str(path), 'sha256': hashlib.sha256(path.read_bytes()).hexdigest()}
        try:
            raw, phdrs = parse_elf(path)
            item.update(verneed_layout(raw, phdrs))
        except Exception as e:
            item['parse_error'] = repr(e)
            result['errors'].append({'file': str(path), 'stage': 'verneed', 'error': repr(e)})
        result['verneed_fixtures'].append(item)
    for path in paths:
        try:
            notes = abi_notes(path)
            result['native_abi_notes'].append({'file': str(path),
                'sha256': hashlib.sha256(path.read_bytes()).hexdigest(),
                'owner_type1_match_count': len(notes), 'notes': notes})
            if len(notes) != 1:
                result['errors'].append({'file': str(path), 'stage': 'abi-note-cardinality',
                                         'error': f'expected unique owner/type=1 note; found {len(notes)}'})
        except Exception as e:
            result['native_abi_notes'].append({'file': str(path),
                'sha256': hashlib.sha256(path.read_bytes()).hexdigest(), 'parse_error': repr(e)})
            result['errors'].append({'file': str(path), 'stage': 'abi-note', 'error': repr(e)})
    return result


if __name__ == '__main__':
    output = ROOT / 'target/os-review-20261003/native-fixture-facts.json'
    output.write_text(json.dumps(main(), indent=2, sort_keys=True) + '\n')
    result = json.loads(output.read_text())
    if result['errors']:
        print(f"extraction errors: {len(result['errors'])}; see {output}", file=sys.stderr)
        raise SystemExit(1)
