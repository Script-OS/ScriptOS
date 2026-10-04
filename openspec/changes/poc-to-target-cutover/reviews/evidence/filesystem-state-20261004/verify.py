#!/usr/bin/env python3
"""Read-only audit verification. Does not compile or execute Rust consumers."""
import argparse, hashlib, json, pathlib, re, zipfile

E=pathlib.Path(__file__).resolve().parent
ROOT=E.parents[5]
def sha(data):return hashlib.sha256(data).hexdigest()
def read(name):return json.loads((E/name).read_text())

def main():
    p=argparse.ArgumentParser();p.add_argument('--current',action='store_true');args=p.parse_args()
    manifest=read('manifest.json')
    assert manifest['baseline_head']=='277a3248960d096c3879dc2218e7be61021d2a3c'
    assert set(manifest['members'])=={v.name for v in E.iterdir() if v.is_file() and v.name!='manifest.json'}
    for path,record in manifest['members'].items():
        data=(E/path).read_bytes();assert sha(data)==record['sha256'] and len(data)==record['bytes'],path
    inputs=read('inputs.json');publication=read('publication.json');census=read('census.json')
    runs=read('runs.json');check=read('root-check.json');inventory=read('inventory.json')
    assert len(inputs['inputs'])==727 and len(inputs['foreign'])==34
    assert inputs['head']==manifest['baseline_head']==publication['baseline_head']
    with zipfile.ZipFile(E/'inputs.zip') as z:
        assert set(z.namelist())==set(inputs['inputs'])
        for path,record in inputs['inputs'].items():
            data=z.read(path);assert sha(data)==record['sha256'] and len(data)==record['bytes'],path
            if args.current:
                current=(ROOT/path).read_bytes()
                if path in publication['navigation']:
                    text=current.decode()
                    for insertion in publication['navigation'][path]['insertions']:
                        assert text.count(insertion['text'])==1
                        text=text.replace(insertion['text'],'',1)
                    current=text.encode()
                assert current==data,path
        names=[]
        for test in census['default_feature_lib_tests']['tests']:
            lines=z.read(test['source_path']).decode().splitlines()
            assert lines[test['attribute_line']-1].strip()=='#[test]'
            assert re.match(r'fn '+re.escape(test['function'])+r'\(',lines[test['function_line']-1].strip())
            assert test['full_test_name']==test['module']+'::'+test['function']
            names.append(test['full_test_name'])
        original=next(r for r in runs if r['kind']=='original_test')
        assert len(names)==len(set(names))==15 and sorted(names)==sorted(original['actual_tests'])
        assert sorted(names)==check['qualified_original_tests']
        assert original['returncode']==0 and original['summaries'][0].startswith('ok. 15 passed; 0 failed; 0 ignored;')
        assert original['argv'][-1]=='--test-threads=1' and '--lib' in original['argv']
        assert '--features' not in original['argv']
        assert sum(len(v) for v in inventory['tests']['declarations'].values())==14
        for record in inventory['files']:assert sha(z.read(record['path']))==record['sha256']
        assert len(check['compiled_local_inputs'])==19
        assert set(check['compiled_local_inputs'])<=set(inputs['inputs'])
        assert check['compiled_local_inputs']==read('local-dependencies.json')['actual_compiled_local_dependency_paths']
        assert len(check['physical_ram_global_callers'])==5
        for caller in check['physical_ram_global_callers']:
            assert z.read(caller['path']).decode().splitlines()[caller['line']-1].strip()==caller['text']
        for slice_ in read('source-slices.json'):
            data=z.read(slice_['path']);lines=data.decode().splitlines()
            assert sha(data)==slice_['source_sha256']
            assert slice_['numbered_lines']==[f'{n}: {lines[n-1]}' for n in range(slice_['start'],slice_['end']+1)]
    assert sha((E/'inputs.zip').read_bytes())==census['frozen_input']['archive_sha256']
    accepted=['safe_ram_threads','safe_registry_handoff','safe_global_alias']
    assert check['accepted_compile_only']==accepted and not check['rust_witness_functions_executed']
    with zipfile.ZipFile(E/'raw-execution.zip') as raw:
        for record in runs:
            assert record['before']['all_equal'] and record['after']['all_equal']
            assert record['returncode']==record['expected_returncode']
            for stream in ['stdout','stderr']:
                assert sha(raw.read('filesystem-state-root/'+record['id']+'.'+stream))==record[stream+'_sha256']
        for name in accepted+['owned_ram_control']:
            assert raw.read('filesystem-state-root/'+name+'.rs').startswith(b'#![forbid(unsafe_code)]')
            record=next(r for r in runs if r['id']==name)
            assert '--emit=metadata' in record['argv'] and '--crate-type' in record['argv']
            assert record['kind']==('expected_compile_rejection_no_execution' if name=='owned_ram_control' else 'compile_only_no_execution')
            assert record['returncode']==(1 if name=='owned_ram_control' else 0)
        assert b'E0277' in raw.read('filesystem-state-root/owned_ram_control.stderr')
        assert b'cannot be sent between threads safely' in raw.read('filesystem-state-root/owned_ram_control.stderr')
    with zipfile.ZipFile(E/'owned-documents.zip') as owned:
        assert set(owned.namelist())==set(publication['owned_documents']) and len(owned.namelist())==5
        task_count=0
        for path,record in publication['owned_documents'].items():
            data=owned.read(path);assert sha(data)==record['sha256'] and len(data)==record['bytes']
            if path.endswith('tasks.md'):
                assert '- [x]' not in data.decode();task_count+=data.decode().count('- [ ]')
            if path.endswith('20261004-filesystem-state.md'):
                assert re.findall(r'^\| (GF\d+) \|',data.decode(),re.M)==[f'GF{n:02d}' for n in range(1,17)]
            if args.current:assert (ROOT/path).read_bytes()==data,path
        assert task_count==4
    validations=read('validation.json');assert len(validations)==2
    for record in validations:
        assert record['returncode']==0 and record['argv'][-1]=='--strict'
        for stream in ['stdout','stderr']:assert sha((E/record[stream+'_file']).read_bytes())==record[stream+'_sha256']
    initial=read('initial-validation.json');assert len(initial)==1 and initial[0]['returncode']==1
    correction=read('preparation-correction.json');assert correction['cause']=='missing_machine_readable_skip_specs_configuration'
    assert not correction['rust_tests_or_compile_witnesses_rerun']
    cleanup=read('cleanup.json');assert len(cleanup['records'])==2
    assert all(r['initially_absent'] and r['removed'] for r in cleanup['records'])
    if args.current:
        for record in cleanup['records']:assert not pathlib.Path(record['path']).exists()
        for path,record in publication['navigation'].items():assert sha((ROOT/path).read_bytes())==record['working_after_sha256']
    print('OK: 16 clauses; 727 inputs; 34 foreign; 15 original tests; 3 compile-only accepts; 1 expected rejection; 4 unchecked tasks; 2 strict validations'+('; current inputs, documents and cleanup verified' if args.current else ''))

if __name__=='__main__':main()
