#!/usr/bin/env python3
"""Read-only checks of historical evidence; never compile or execute Rust."""
import argparse, hashlib, json, pathlib, re, zipfile

E=pathlib.Path(__file__).resolve().parent
ROOT=E.parents[5]
BASE='1ae1500b9015dd862d7fefba3e7d0438afe86902'
def sha(data):return hashlib.sha256(data).hexdigest()
def read(name):return json.loads((E/name).read_text())

def main():
    parser=argparse.ArgumentParser();parser.add_argument('--current',action='store_true');args=parser.parse_args()
    manifest=read('manifest.json');assert manifest['baseline_head']==BASE
    assert set(manifest['members'])=={p.name for p in E.iterdir() if p.is_file() and p.name!='manifest.json'}
    for name,record in manifest['members'].items():
        data=(E/name).read_bytes();assert sha(data)==record['sha256'] and len(data)==record['bytes'],name
    inputs=read('inputs.json');runs=read('runs.json');census=read('census.json');pub=read('publication.json');check=read('root-check.json')
    assert inputs['head']==inputs['freeze_finished_head']==pub['baseline_head']==check['baseline_head']==BASE
    assert len(inputs['inputs'])==inputs['input_count']==716 and len(inputs['foreign_dirty_at_freeze'])==38
    assert len(inputs['compile_scope'])==24
    assert sha((E/'inputs.zip').read_bytes())==census['frozen_archive_sha256']
    drift={}
    with zipfile.ZipFile(E/'inputs.zip') as frozen:
        assert set(frozen.namelist())==set(inputs['inputs'])
        for path,record in inputs['inputs'].items():
            data=frozen.read(path);assert sha(data)==record['sha256'] and len(data)==record['bytes'],path
            if args.current:
                file=ROOT/path;current=file.read_bytes() if file.is_file() else None
                if current is not None and path in pub['navigation']:
                    text=current.decode()
                    for ins in pub['navigation'][path]['insertions']:
                        assert text.count(ins['text'])==1,path
                        text=text.replace(ins['text'],'',1)
                    current=text.encode()
                if current!=data:drift[path]={'frozen_sha256':record['sha256'],'current_sha256':sha(current) if current is not None else None}
        names=[]
        source=frozen.read('crates/layout-core/src/lib.rs').decode().splitlines();assert len(source)==census['source_line_count']==846
        for test in census['tests']:
            assert source[test['attribute_line']-1].strip()=='#[test]'
            assert re.fullmatch(r'\s*fn '+re.escape(test['name'])+r'\(\) \{',source[test['function_line']-1])
            assert test['full_test_name']=='tests::'+test['name'];names.append(test['full_test_name'])
        originals=[r for r in runs if r['kind']=='original_test'];assert len(originals)==1
        original=originals[0]
        assert len(names)==len(set(names))==census['original_test_count']==9
        assert sorted(names)==sorted(original['actual_tests'])==check['original_tests']
        assert original['summaries']==['ok. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s']
        assert original['argv']==['rustup','run','stable','cargo','test','--locked','--offline','-p','layout-core','--lib','--','--test-threads=1']
        assert census['tests_executed_once'] and not check['original_tests_rerun']
        for slice_ in read('source-slices.json'):
            data=frozen.read(slice_['path']);lines=data.decode().splitlines();assert sha(data)==slice_['source_sha256']
            assert slice_['numbered_lines']==[f'{n}: {lines[n-1]}' for n in range(slice_['start'],slice_['end']+1)]
        for record in read('inventory.json')['tracked_source_readme_cargo_files'].values():
            # This inventory is a preliminary three-crate gap census, not all compiled inputs.
            if record['path'].startswith('crates/layout-core/'):
                assert sha(frozen.read(record['path']))==record['sha256'],record['path']
    assert len(runs)==8
    with zipfile.ZipFile(E/'raw-execution.zip') as raw:
        for run in runs:
            assert run['returncode']==0
            assert run['before']['compile_scope_equal'] and run['after']['compile_scope_equal']
            assert not run['before']['global_input_drift'] and not run['after']['global_input_drift']
            for stream in ['stdout','stderr']:assert sha(raw.read('layout-core-root/'+run['id']+'.'+stream))==run[stream+'_sha256']
        assert raw.read('layout-core-root/owned-observer.rs').startswith(b'#![forbid(unsafe_code)]')
        observations=read('observations.json')
        assert observations['count']==len(observations['lines'])==23
        assert raw.read('layout-core-root/owned-observer-run.stdout').decode().splitlines()==observations['lines']
        assert observations['original_rlib_executed'] and not observations['actual_device_pte_or_guest']
        assert not observations['statistical_uniformity_or_aslr_proved'] and observations['sample_draws']==192
        assert not read('initial-preflight.json')['compiler_launched'] and read('initial-preflight.json')['original_tests_executed']==0
    deps=read('local-dependencies.json');assert deps['actual_compiled_local_dependency_paths']==check['actual_compiled_local_inputs']==['crates/layout-core/src/lib.rs']
    assert deps['all_frozen_before_execution'] and deps['registry_stdlib_and_toolchain_bytes_not_fully_frozen']
    assert not read('luna-pre-publication.json')['anomalies']
    assert check['new_confirmed_defect_count']==pub['new_repair_proposal_count']==0 and not check['guest_executed']
    with zipfile.ZipFile(E/'owned-documents.zip') as owned:
        assert set(owned.namelist())==set(pub['owned_documents']) and len(owned.namelist())==1
        for path,record in pub['owned_documents'].items():
            data=owned.read(path);assert sha(data)==record['sha256'] and len(data)==record['bytes']
            assert re.findall(r'^\| (LY\d+) \|',data.decode(),re.M)==check['clauses']==[f'LY{i:02d}' for i in range(1,19)]
            if args.current:assert (ROOT/path).read_bytes()==data,path
    validation=read('validation.json');assert len(validation)==1
    for run in validation:
        assert run['returncode']==0 and run['argv']==['openspec','validate','poc-to-target-cutover','--strict']
        for stream in ['stdout','stderr']:assert sha((E/run[stream+'_file']).read_bytes())==run[stream+'_sha256']
    cleanup=read('cleanup.json');assert len(cleanup['records'])==3 and cleanup['only_this_audits_exclusive_paths_removed']
    assert all(r['initially_absent'] and r['removed'] for r in cleanup['records'])
    if args.current:
        for record in cleanup['records']:assert not pathlib.Path(record['path']).exists()
        scoped=sorted(set(drift)&set(check['current_review_scope']))
        print(json.dumps({'current_input_drift':drift,'current_review_scope_drift':scoped,
                          'historical_execution_does_not_attest_current_build':True},ensure_ascii=False,indent=2))
        assert not scoped,'reviewed source changed; historical evidence remains separately verifiable'
    print('OK: 18 clauses; 716 frozen inputs; 9 original tests once; 23 numeric observations; 1 compiled local input; strict validation; no new confirmed defect')

if __name__=='__main__':main()
