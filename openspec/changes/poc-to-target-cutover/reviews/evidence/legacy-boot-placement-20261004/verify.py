import argparse, hashlib, json, pathlib, re, struct, zipfile

P = pathlib.Path(__file__).resolve().parent
parser = argparse.ArgumentParser(); parser.add_argument('--current', action='store_true'); args = parser.parse_args()
sha = lambda b: hashlib.sha256(b).hexdigest()
manifest = json.loads((P / 'manifest.json').read_text())
assert {p.name for p in P.iterdir() if p.is_file()} == {'manifest.json'} | {r['path'] for r in manifest['members']}
for r in manifest['members']:
    b = (P / r['path']).read_bytes(); assert len(b) == r['bytes'] and sha(b) == r['sha256'], r['path']
idx = json.loads((P / 'input-index.json').read_text()); scope = json.loads((P / 'scope.json').read_text()); pub = json.loads((P / 'publication.json').read_text())
assert len(idx['inputs']) == 161 and sum(r['kind'] == 'source' for r in idx['inputs']) == 150
assert [r['id'] for r in scope['clauses']] == [f'BP{i:02d}' for i in range(1, 19)]
assert scope['new_findings'] == 0 and scope['new_repair_proposals'] == []
assert scope['confirmed_existing_findings'] == ['legacy-boot-image-hpa-overlap']
assert scope['existing_hpa_checked_tasks'] == 0 and scope['existing_hpa_unchecked_tasks'] == 5
assert not scope['implementation_files_modified'] and not scope['qemu_executed'] and not scope['login_shell_app_deps_verified']
assert scope['rust_tests_executed'] == 0 and scope['legacy_kernel_release_build_executed'] and not scope['formal_native_build_executed']
with zipfile.ZipFile(P / 'inputs.zip') as inputs, zipfile.ZipFile(P / 'checks.zip') as z:
    assert inputs.testzip() is None and z.testzip() is None
    assert len(z.namelist()) == len(set(z.namelist()))
    assert sorted(inputs.namelist()) == sorted(r['path'] for r in idx['inputs'])
    for r in idx['inputs']:
        b = inputs.read(r['path']); assert len(b) == r['bytes'] and sha(b) == r['sha256'], r['path']
    log = json.loads(z.read('commands.json'))
    assert len(log['commands']) == 12 and [r['rc'] for r in log['commands']] == [0] * 8 + [1, 0, 0, 0]
    assert [r['guarded_input_count'] for r in log['commands']] == [148] * 7 + [161, 148, 161, 161, 161]
    for r in log['commands']:
        z.read('validation/' + r['stdout']); z.read('validation/' + r['stderr'])
    for r in log['commands'][:10]:
        assert r['before_drift'] == []
        if r['rc'] == 0: assert r['after_drift'] == []
    failed = log['commands'][8]
    assert failed['started_utc'] is None and failed['ended_utc'] is None and failed['after_drift'] is None
    assert failed['observed_result_recorded_utc'] and 'No replay is claimed' in failed['log_collection']
    assert b'AssertionError: _start' in z.read('validation/' + failed['stderr'])
    for r in [failed, log['commands'][9]]: assert sha(z.read(r['adapter_archive'])) == r['adapter_sha256']
    for n, h in log['adapters'].items(): assert sha(z.read(n)) == h
    for r in log['commands'][10:]:
        assert not set(r['before_drift'] + r['after_drift']) - {'crates/hivebase/src/lifecycle.rs'}
    dependency = json.loads(z.read('dependency-closure.json'))
    assert dependency['local_compiler_dependency_count'] == 95 and dependency['all_local_compiler_inputs_frozen_before_build']
    frozen_before_build = {r['path'] for r in idx['inputs'] if 'guarded_from_command' not in r}
    assert set(dependency['local_compiler_dependencies']) <= frozen_before_build
    assert len(frozen_before_build) == 148
    for n, r in scope['artifacts'].items():
        b = z.read(n); assert len(b) == r['bytes'] and sha(b) == r['sha256'], n
    for r in dependency['dep_info']:
        b = z.read('artifacts/' + r['path']); assert len(b) == r['bytes'] and sha(b) == r['sha256']
    inventory = json.loads(z.read('luna/boot-placement-inventory/inventory.json'))
    assert inventory['head_stable'] and inventory['all_input_hashes_stable']
    for r in inventory['inputs']:
        b = inputs.read(r['path']); assert len(b) == r['bytes'] and sha(b) == r['sha256'], r['path']
    for r in scope['supplemental_inventory_inputs']:
        b = z.read('supplemental-inputs/' + r['path']); assert len(b) == r['bytes'] and sha(b) == r['sha256']
        if r['path'].endswith('/tasks.md'):
            counts = {'checked': len(re.findall(rb'^- \[[xX]\]', b, re.M)), 'unchecked': len(re.findall(rb'^- \[ \]', b, re.M))}
            assert counts == scope['status_sync_tasks'][r['path'].split('/')[2]]
    for path, r in pub['owned_documents'].items():
        b = z.read('owned-documents/' + path); assert len(b) == r['bytes'] and sha(b) == r['sha256'], path
    for path, row in pub['navigation'].items():
        before = z.read('navigation-before/' + path); assert sha(before) == row['working_before_sha256']
        after = before
        for rep in row['replacements']:
            assert after.count(rep['old'].encode()) == 1; after = after.replace(rep['old'].encode(), rep['new'].encode(), 1)
        for ins in row['insertions']:
            anchor = ins['anchor'].encode(); assert after.count(anchor) == 1
            at = after.index(anchor) + (len(anchor) if ins['after'] else 0)
            after = after[:at] + ins['text'].encode() + after[at:]
        assert sha(after) == row['working_after_sha256']
    facts = json.loads(z.read('placement-facts.json')); elf = z.read('artifacts/kernel.elf'); flat = z.read('artifacts/kernel-flat.bin')
    assert elf[:6] == b'\x7fELF\x02\x01' and sha(elf) == facts['elf_sha256'] and sha(flat) == facts['flat_sha256']
    header = struct.unpack_from('<16sHHIQQQIHHHHHH', elf)
    _, typ, machine, _, entry, phoff, shoff, _, _, phsize, phnum, shsize, shnum, _ = header
    assert typ == 2 and machine == 243 and entry == 0x85000000
    loads = []
    for i in range(phnum):
        ptype, flags, off, va, pa, fs, ms, align = struct.unpack_from('<IIQQQQQQ', elf, phoff + i * phsize)
        if ptype == 1: loads.append({'ordinal': i, 'offset': off, 'virtual_start': va, 'physical_start': pa, 'file_bytes': fs, 'memory_bytes': ms, 'end': pa + ms, 'flags': flags, 'alignment': align})
    assert loads == facts['loads'] and len(loads) == 3
    assert max(r['end'] for r in loads) == facts['kernel_memory_end'] == 0x855e5030
    assert facts['kernel_memory_span'] == 0x5e5030 and len(flat) == facts['flat_bytes'] == 716568
    sections = [struct.unpack_from('<IIQQQQIIQQ', elf, shoff + i * shsize) for i in range(shnum)]
    symbols = {}
    for s in sections:
        if s[1] != 2: continue
        st = sections[s[6]]; strings = elf[st[4]:st[4] + st[5]]
        for at in range(s[4], s[4] + s[5], s[9]):
            name, info, _, _, value, size = struct.unpack_from('<IBBHQQ', elf, at)
            text = strings[name:strings.find(b'\0', name)].decode(); symbols[text] = {'name': text, 'value': value, 'bytes': size, 'info': info}
    for r in facts['selected_symbols']: assert symbols[r['name']] == r
    assert facts['production_runtime_cell_bytes'] == 0x470000 and facts['kernel_thread_stack_array_bytes'] == 0x80000
    placements = facts['A_placement_slots']; assert placements[0]['start'] == entry and placements[-1]['end'] == 0x87000000
    assert all(a['end'] == b['start'] for a, b in zip(placements, placements[1:]))
    assert facts['guest_slots'] == 16 and facts['minimum_slots_if_all_existing_non_kernel_capacities_retained'] == 18
    assert facts['minimum_bytes_under_same_condition'] == 36 * 1024 * 1024
    expected = []
    for guest, delta in [('A', 0), ('B', 0x2000000)]:
        for slot in placements[1:3]:
            for load in loads:
                start = max(slot['start'], load['physical_start']); end = min(slot['end'], load['end'])
                if start < end: expected.append({'guest': guest, 'image_slot': slot['name'], 'kernel_load_ordinal': load['ordinal'], 'start': start + delta, 'end': end + delta})
    assert expected == facts['conflicts'] and len(expected) == 4
drift = []
if args.current:
    root = next(p for p in P.parents if (p / 'Cargo.toml').is_file() and (p / 'openspec').is_dir())
    for r in idx['inputs'] + scope['supplemental_inventory_inputs']:
        path = root / r['path']; b = path.read_bytes() if path.is_file() else b''
        if r['path'] in pub['navigation']:
            row = pub['navigation'][r['path']]
            for ins in reversed(row['insertions']): b = b.replace(ins['text'].encode(), b'', 1)
            for rep in reversed(row['replacements']): b = b.replace(rep['new'].encode(), rep['old'].encode(), 1)
        if sha(b) != r['sha256']: drift.append(r['path'])
    for path, r in pub['owned_documents'].items():
        b = (root / path).read_bytes() if (root / path).is_file() else b''
        if len(b) != r['bytes'] or sha(b) != r['sha256']: drift.append(path)
    for path, row in pub['navigation'].items():
        if sha((root / path).read_bytes()) != row['working_after_sha256']: drift.append(path)
print(json.dumps({'verified': True, 'clauses': 18, 'legacy_kernel_builds': 1, 'actual_kernel_loads': 3, 'confirmed_A_B_conflicts': 4, 'commands': 12, 'adapter_failures_retained': 1, 'new_proposals': 0, 'current_input_drift': sorted(set(drift)), 'limits': 'Reads archive bytes only; no archived script/binary execution, service builds, QEMU, formal Native or login/app-deps validation.'}, ensure_ascii=False))
