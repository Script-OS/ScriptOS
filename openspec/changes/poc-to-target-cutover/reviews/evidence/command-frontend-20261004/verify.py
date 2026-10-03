#!/usr/bin/env python3
"""Read-only verification of frozen audit evidence. Never builds or runs Rust."""
import argparse, hashlib, json, pathlib, re, zipfile

E = pathlib.Path(__file__).resolve().parent
ROOT = E.parents[5]
def sha(data): return hashlib.sha256(data).hexdigest()
def read(name): return json.loads((E/name).read_text())

def main():
    parser=argparse.ArgumentParser()
    parser.add_argument('--current',action='store_true')
    args=parser.parse_args()
    manifest=read('manifest.json')
    assert manifest['baseline_head']=='736f8393f37fcbc4caf6178b6c6ae358fa8a8b34'
    for path,record in manifest['members'].items():
        data=(E/path).read_bytes()
        assert len(data)==record['bytes'] and sha(data)==record['sha256'],path
    inputs=read('inputs.json');inventory=read('inventory.json');publication=read('publication.json')
    runs=read('runs.json');supplement=read('supplement-runs.json');check=read('root-check.json')
    assert len(inputs['inputs'])==719 and len(inputs['foreign'])==34
    with zipfile.ZipFile(E/'inputs.zip') as z:
        assert set(z.namelist())==set(inputs['inputs'])
        for path,record in inputs['inputs'].items():
            data=z.read(path)
            assert len(data)==record['bytes'] and sha(data)==record['sha256'],path
            if args.current:
                current=(ROOT/path).read_bytes()
                if path in publication['navigation']:
                    text=current.decode()
                    for insertion in publication['navigation'][path]['insertions']:
                        assert text.count(insertion['text'])==1,path
                        text=text.replace(insertion['text'],'',1)
                    current=text.encode()
                assert current==data,path
        actual=[]
        for record in inventory['tests']:
            source=z.read(record['path']);lines=source.decode().splitlines()
            assert sha(source)==record['sha256']
            run=next(r for r in runs if r['id']==pathlib.Path(record['path']).stem)
            names=[]
            for test in record['tests']:
                assert lines[test['attribute_line']-1].strip()=='#[test]'
                assert re.match(r'fn '+re.escape(test['name'])+r'\(',lines[test['function_line']-1].strip())
                names.append(test['name'])
            assert set(names)==set(run['actual_tests']) and len(names)==len(run['actual_tests'])
            assert run['returncode']==0 and run['summaries'][0].startswith(f'ok. {len(names)} passed; 0 failed; 0 ignored;')
            actual.extend(pathlib.Path(record['path']).stem+'::'+n for n in names)
        assert len(actual)==len(set(actual))==51
        assert sorted(actual)==check['qualified_tests']
        lib=z.read('crates/apps/src/lib.rs').decode();edit=z.read('crates/apps/src/line_edit.rs').decode()
        svc=z.read('crates/sos-services/src/lib.rs').decode()
        commands=re.findall(r'b"([a-z0-9]+)"',edit.split('pub const COMMANDS:')[1].split('];',1)[0])
        bins=re.findall(r'name: "([a-z0-9]+)"',svc.split('pub const BIN_APPS:')[1].split('];',1)[0])
        builtin=re.findall(r'b"([a-z0-9]+)" => ShellCmd::',lib.split('pub fn classify(')[1].split('\n    }',1)[0])
        assert len(commands)==34 and len(bins)==35 and len(builtin)==8
        assert len(set(bins)|set(builtin))==43
        assert sorted((set(bins)|set(builtin))-set(commands))==check['command_table']['missing']
        assert commands[32:]==['write','ws']
        assert len(check['actual_compiled_local_dependency_paths'])==118
        assert set(check['actual_compiled_local_dependency_paths'])<=set(inputs['inputs'])
        for slice_ in read('source-slices.json'):
            source=z.read(slice_['path']);lines=source.decode().splitlines()
            assert sha(source)==slice_['source_sha256']
            assert slice_['numbered_lines']==[f'{n}: {lines[n-1]}' for n in range(slice_['start'],slice_['end']+1)]
    with zipfile.ZipFile(E/'raw-execution.zip') as raw:
        for record in runs+supplement['runs']:
            for stream in ['stdout','stderr']:
                data=raw.read('command-frontend-root/'+record['id']+'.'+stream)
                assert sha(data)==record[stream+'_sha256']
            assert record['before']['all_equal'] and record['after']['all_equal']
            assert record['returncode']==(101 if record['id']=='metadata' else 0)
        for name in ['safe_raw_reader','safe_raw_wrappers']:
            assert raw.read('command-frontend-root/'+name+'.rs').startswith(b'#![forbid(unsafe_code)]')
            record=next(r for r in runs if r['id']==name)
            assert record['kind']=='compile_only_no_execution' and '--emit=metadata' in record['argv']
        pm=raw.read('command-frontend-root/pm-run.stdout').decode().splitlines()
        assert pm==check['pm_observations'] and len(pm)==4
        assert pm[0]=='unterminated_full argc=1 actual_writes=1025 max_relative_offset=1024 guard=0x00'
        assert 'omitted=write,ws' in raw.read('command-frontend-root/completion-capacity-run.stdout').decode()
        with zipfile.ZipFile(E/'inputs.zip') as z:
            source=z.read('crates/sos-services/src/bin/service_pm.rs').decode()
        extraction=raw.read('command-frontend-pm-observer/original-functions.rs').decode()
        for function in supplement['function_checks']:
            start=source.index('fn '+function['name']+'(');opening=source.index('{',start)
            level=1;end=opening+1
            while level:
                if source[end]=='{':level+=1
                elif source[end]=='}':level-=1
                end+=1
            exact=source[start:end]
            assert exact in extraction and sha(exact.encode())==function['sha256']
            assert source[:start].count('\n')+1==function['physical_line']
    task_count=0
    with zipfile.ZipFile(E/'owned-documents.zip') as owned:
        assert len(owned.namelist())==len(publication['owned_documents'])==13
        for path,record in publication['owned_documents'].items():
            data=owned.read(path)
            assert sha(data)==record['sha256'] and len(data)==record['bytes']
            if path.endswith('/tasks.md'):
                text=data.decode();assert '- [x]' not in text;task_count+=text.count('- [ ]')
            if path.endswith('20261004-command-frontend.md'):
                assert re.findall(r'^\| (CF\d+) \|',data.decode(),re.M)==[f'CF{n:02d}' for n in range(1,28)]
            if args.current:assert (ROOT/path).read_bytes()==data,path
    assert task_count==10
    validation=read('validation.json');assert len(validation)==4
    for record in validation:
        assert record['returncode']==0
        for stream in ['stdout','stderr']:
            assert sha((E/record[stream+'_file']).read_bytes())==record[stream+'_sha256']
    cleanup=read('cleanup.json');assert len(cleanup['records'])==2
    assert all(r['initially_absent'] and r['removed'] for r in cleanup['records'])
    if args.current:
        for r in cleanup['records']:assert not pathlib.Path(r['path']).exists()
        for path,nav in publication['navigation'].items():
            assert sha((ROOT/path).read_bytes())==nav['working_after_sha256']
    print('OK: 27 clauses; 719 inputs; 34 foreign; 51 original tests; 2 compile-only witnesses; 12 completion and 4 safe PM observations; 10 unchecked tasks; 4 strict validations'+('; current files and cleanup verified' if args.current else ''))

if __name__=='__main__': main()
