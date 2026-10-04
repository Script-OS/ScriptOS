#!/usr/bin/env python3
"""Read-only evidence checks; never compile or execute Rust consumers."""
import argparse, hashlib, json, pathlib, re, zipfile

E = pathlib.Path(__file__).resolve().parent
ROOT = E.parents[5]
BASE = 'cbe5b8479eaff0503f41aacea255490cef7c2975'
def sha(data): return hashlib.sha256(data).hexdigest()
def read(name): return json.loads((E / name).read_text())

def main():
    parser = argparse.ArgumentParser(); parser.add_argument('--current', action='store_true')
    args = parser.parse_args()
    manifest = read('manifest.json')
    assert manifest['baseline_head'] == BASE
    assert set(manifest['members']) == {p.name for p in E.iterdir() if p.is_file() and p.name != 'manifest.json'}
    for name, record in manifest['members'].items():
        data = (E / name).read_bytes()
        assert sha(data) == record['sha256'] and len(data) == record['bytes'], name
    inputs = read('inputs.json'); runs = read('runs.json'); publication = read('publication.json')
    census = read('census.json'); check = read('root-check.json'); candidate = read('candidate-retirement.json')
    assert inputs['head'] == publication['baseline_head'] == BASE
    assert len(inputs['inputs']) == 729 and len(inputs['foreign']) == 34
    assert sha((E / 'inputs.zip').read_bytes()) == census['frozen_archive_sha256']
    drift = {}
    with zipfile.ZipFile(E / 'inputs.zip') as frozen:
        assert set(frozen.namelist()) == set(inputs['inputs'])
        for path, record in inputs['inputs'].items():
            data = frozen.read(path); assert sha(data) == record['sha256'] and len(data) == record['bytes'], path
            if args.current:
                file = ROOT / path; current = file.read_bytes() if file.is_file() else None
                if current is not None and path in publication['navigation']:
                    text = current.decode()
                    for insertion in publication['navigation'][path]['insertions']:
                        assert text.count(insertion['text']) == 1, path
                        text = text.replace(insertion['text'], '', 1)
                    current = text.encode()
                if current != data:
                    drift[path] = {'frozen_sha256': record['sha256'], 'current_sha256': sha(current) if current is not None else None}
        names = []
        for test in census['tests']:
            lines = frozen.read(test['source_path']).decode().splitlines()
            assert lines[test['attribute_line'] - 1].strip() == '#[test]'
            assert re.match(r'fn ' + re.escape(test['name']) + r'\(', lines[test['function_line'] - 1].strip())
            assert test['full_test_name'] == 'tests::' + test['name']; names.append(test['full_test_name'])
        original = next(r for r in runs if r['kind'] == 'original_test')
        assert len(names) == len(set(names)) == census['original_test_count'] == 4
        assert sorted(names) == sorted(original['actual_tests']) == check['original_tests']
        assert original['summaries'] == ['ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s']
        assert original['argv'][-1] == '--test-threads=1' and '--lib' in original['argv'] and '--features' not in original['argv']
        assert census['tests_executed_once'] and not check['original_tests_rerun']
        for record in read('inventory.json')['source_files']:
            assert sha(frozen.read(record['path'])) == record['sha256']
        for slice_ in read('source-slices.json'):
            data = frozen.read(slice_['path']); lines = data.decode().splitlines()
            assert sha(data) == slice_['source_sha256']
            assert slice_['numbered_lines'] == [f'{n}: {lines[n - 1]}' for n in range(slice_['start'], slice_['end'] + 1)]
        assert check['actual_compiled_local_inputs'] == ['crates/virtio-blk/src/lib.rs']
        assert check['actual_compiled_local_inputs'] == read('local-dependencies.json')['actual_compiled_local_dependency_paths']
        assert len(candidate['confirmed_groups']) == 4
        assert [g['id'] for g in candidate['confirmed_groups']] == [f'LEGBLK-{n}' for n in range(1, 5)]
        assert all(g['priority'] == 2 for g in candidate['confirmed_groups'])
        assert len(candidate['legacy_test_mappings']) == 4
        for mapping in candidate['legacy_test_mappings']:
            assert mapping['old_test'] in names
            assert ('fn ' + mapping['replacement_test'] + '(') in frozen.read(mapping['replacement_path']).decode()
        assert candidate['replacement_tests_not_run_in_this_audit'] and candidate['legacy_used_len_not_reported_as_defect']
        assert not candidate['implementation_changed_by_this_audit'] and not candidate['legacy_upgrade_project_created']
        for path in candidate['candidate_consumer_paths']: assert path in inputs['inputs']
    with zipfile.ZipFile(E / 'raw-execution.zip') as raw:
        for record in runs:
            assert record['returncode'] == 0
            assert record['before']['all_equal'] and record['after']['all_equal']
            assert record['before']['input_count'] == record['after']['input_count'] == 729
            for stream in ['stdout', 'stderr']:
                assert sha(raw.read('legacy-block-root/' + record['id'] + '.' + stream)) == record[stream + '_sha256']
        for name in ['safe_raw_addresses', 'safe_address_mutation']:
            assert raw.read('legacy-block-root/' + name + '.rs').startswith(b'#![forbid(unsafe_code)]')
            record = next(r for r in runs if r['id'] == name)
            assert record['kind'] == 'compile_only_no_execution' and '--emit=metadata' in record['argv']
        observations = read('observations.json')
        assert observations['count'] == len(observations['lines']) == 10
        assert raw.read('legacy-block-root/owned-observer-run.stdout').decode().splitlines() == observations['lines']
        assert observations['owned_aligned_memory_only'] and not observations['actual_device_or_guest']
        assert observations['primitive_late_completion_not_transfer_reset_observation']
        lowering = read('lowering-run.json')
        assert lowering['returncode'] == 0 and lowering['source_from_pre_execution_archive']
        assert not lowering['service_linked'] and not lowering['machine_code_executed']
        assert lowering['source_sha256'] == inputs['inputs']['crates/virtio-blk/src/lib.rs']['sha256']
        assert sha(raw.read('legacy-block-root/frozen-virtio-blk.rs')) == lowering['source_sha256']
        assert sha((E / 'legacy-block-rv64.s').read_bytes()) == lowering['artifact_sha256']
        for stream in ['stdout', 'stderr']:
            assert sha(raw.read('legacy-block-root/rv64-lowering.' + stream)) == lowering[stream + '_sha256']
        preflight = read('lowering-preflight-notes.json')
        assert not preflight['compiler_launched'] and not preflight['original_tests_rerun']
    assert not check['raw_address_witness_functions_executed']
    with zipfile.ZipFile(E / 'owned-documents.zip') as owned:
        assert set(owned.namelist()) == set(publication['owned_documents']) and len(owned.namelist()) == 1
        for path, record in publication['owned_documents'].items():
            data = owned.read(path); assert sha(data) == record['sha256'] and len(data) == record['bytes']
            assert re.findall(r'^\| (LB\d+) \|', data.decode(), re.M) == [f'LB{n:02d}' for n in range(1, 21)]
            if args.current: assert (ROOT / path).read_bytes() == data, path
    validation = read('validation.json'); assert len(validation) == 3
    for record in validation:
        assert record['returncode'] == 0 and record['argv'][-1] == '--strict'
        for stream in ['stdout', 'stderr']:
            assert sha((E / record[stream + '_file']).read_bytes()) == record[stream + '_sha256']
    cleanup = read('cleanup.json'); assert len(cleanup['records']) == 2
    assert all(r['initially_absent'] and r['removed'] for r in cleanup['records'])
    assert cleanup['only_this_audits_exclusive_paths_removed']
    if args.current:
        for record in cleanup['records']: assert not pathlib.Path(record['path']).exists()
        scope_drift = set(drift) & set(check['scope_current_equal_at_preparation'])
        print(json.dumps({'current_input_drift': drift, 'current_scope_drift': sorted(scope_drift),
                          'historical_tests_do_not_attest_current_workspace': True}, ensure_ascii=False, indent=2))
        assert not scope_drift, 'reviewed source changed; use frozen evidence for the historical findings'
    print('OK: frozen evidence; 20 clauses; 729 inputs; 4 original tests; 2 compile-only accepts; 10 owned-memory observations; RV64 library lowering; four existing C6/C7 retirement groups; 3 strict validations')

if __name__ == '__main__': main()
