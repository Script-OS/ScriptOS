#!/usr/bin/env python3
"""Read-only, scoped historical evidence verification; does not run Cargo."""
from pathlib import Path
import datetime,gzip,hashlib,json,re,subprocess
E=Path(__file__).resolve().parent
R=next(p for p in E.parents if (p/'.git').exists())
def read(p):return json.loads((E/p).read_text())
def sha(b):return hashlib.sha256(b).hexdigest()
def require(ok,message):
    if not ok:raise AssertionError(message)
def git(*args):return subprocess.check_output(['git',*args],cwd=R)
def utc(s):
    d=datetime.datetime.fromisoformat(s.replace('Z','+00:00'))
    require(d.utcoffset().total_seconds()==0,'UTC timestamp');return d
manifest=read('manifest.json');entries=manifest['files']
paths=[x['path'] for x in entries]
require(len(paths)==len(set(paths))==manifest['files_count'] and sorted(paths)==
        sorted(p.relative_to(E).as_posix() for p in E.rglob('*') if p.is_file() and p.name!='manifest.json'),'exact file set')
for x in entries:
    b=(E/x['path']).read_bytes();require(sha(b)==x['sha256'] and len(b)==x['bytes'],x['path'])
baseline=read('baseline-inputs.json');B=baseline['head'];sources={}
require(B==manifest['baseline'] and len(baseline['inputs'])==18,'selected baseline')
for p,x in baseline['inputs'].items():
    b=git('cat-file','blob',x['git_blob']);require(git('rev-parse',B+':'+p).decode().strip()==x['git_blob']
        and sha(b)==x['sha256'] and len(b)==x['bytes'],p+' Git input');sources[p]=b
copies=read('original-copy-map.json');raw={}
require(len(copies)==27 and {x['saved'] for x in copies}=={p.relative_to(E).as_posix() for p in (E/'runs').iterdir()},'raw scope')
for x in copies:
    saved=(E/x['saved']).read_bytes();b=gzip.decompress(saved) if x['compression']=='gzip' else saved
    require(sha(saved)==x['saved_sha256'] and sha(b)==x['original_sha256'] and len(b)==x['bytes'],'raw copy');raw[x['original']]=b
def raw_json(p):return json.loads(raw[p])
pre=raw_json('root-preflight.json');repair=raw_json('observation-repair-v2.json')
require(pre['baseline']==B and pre['targets_initially_absent'],'preflight')
mm='crates/system-services/src/mm_registry.rs'
def reconstruct(patch):
    lines=sources[mm].decode().splitlines(keepends=True);out=[];offset=0
    for line in patch.decode().splitlines(keepends=True):
        if line.startswith('diff --git '):require(line.strip()=='diff --git a/'+mm+' b/'+mm,'test-only patch file')
        elif line.startswith(('index ','--- ','+++ ')):continue
        elif line.startswith('@@ '):
            start=int(re.match(r'@@ -(\d+)',line)[1])-1;out.extend(lines[offset:start]);offset=start
        elif line.startswith(' '):require(lines[offset]==line[1:],'patch context');out.append(line[1:]);offset+=1
        elif line.startswith('+'):out.append(line[1:])
        else:raise AssertionError('patch deletion/unsupported line')
    out.extend(lines[offset:]);return ''.join(out).encode()
v1=reconstruct(raw['observation-tests.patch']);final=reconstruct(raw['observation-tests-v2.patch'])
require(sha(raw['observation-tests.patch'])==pre['observation_patch_sha256']
        and sha(v1)==pre['new_observation_sources_sha256'][mm]==repair['before_sha256'],'initial observation')
require(sha(raw['observation-tests-v2.patch'])==repair['patch_sha256'] and sha(final)==repair['after_sha256']
        and gzip.decompress((E/'final-observation-mm.rs.gz').read_bytes())==final,'final observation')
tests=read('actual-tests.json');names=[];last=None
require(tests['command_count']==len(tests['commands'])==4,'commands')
for n,item in enumerate(tests['commands'],1):
    meta=raw_json('%02d.json'%n);out=raw[meta['stdout_file']];err=raw[meta['stderr_file']]
    require(int(meta['number'])==item['number']==n and meta['rc']==item['rc']==[0,0,101,0][n-1],'actual RC')
    require('--locked' in meta['argv'] and '--offline' in meta['argv'] and '--test-threads=1' in meta['argv'],'locked/offline commands')
    require(meta['env']['CARGO_TARGET_DIR']==pre['target_paths'][0 if n<=2 else 1]
            and meta['env']['RUST_MIN_STACK']=='67108864','environment')
    require((n<=2 and meta['cwd']==str(R)) or (n>=3 and meta['cwd']==pre['worktree']),'checkout')
    start,end=utc(meta['start_utc']),utc(meta['end_utc']);require(start<=end and (last is None or last<=start),'command order');last=end
    require(sha(out)==meta['stdout_sha256'] and sha(err)==meta['stderr_sha256'],'raw output')
    text=out.decode();running=re.findall(r'^running (\d+) tests?$',text,re.M)
    selected=int(running[0]) if running else None;found=re.findall(r'^test (\S+) \.\.\.',text,re.M)
    require(len(running)<=1 and selected==item['selected']==[12,1,None,1][n-1] and found==item['names'],'selection')
    require(re.findall(r'^test result: .*$',text,re.M)==item['result_lines'],'result lines')
    require(found==[x['name'] for x in item['declarations']],'declaration names')
    for d in item['declarations']:
        b=final if n==4 else sources[d['source']]
        require(sha(b)==d['source_sha256'] and b.decode().splitlines()[d['line']-1].strip()==d['declaration'],'physical declaration')
    diag=re.findall(r'MM_REQUEST_NAMESPACE_DIAGNOSTIC[^\n]+',text);require(diag==item['diagnostics'],'raw diagnostics')
    if n==3:require(not out and b'cannot find' in err and b'MmSystemMemoryRequest' in err,'compile failure before selection')
    else:
        filtered=[253,1091,None,266][n-1]
        require(re.search(r'test result: ok\. %d passed; 0 failed; 0 ignored; 0 measured; %d filtered out;'%(selected,filtered),text),'actual test summary')
    if n<=2:names.extend(found)
    if n==4:
        require('--exact' in meta['argv'] and '--nocapture' in meta['argv'],'exact observation')
        require(diag==['MM_REQUEST_NAMESPACE_DIAGNOSTIC device_request=2 dma_request=%d authenticated_decoded_target=true high_water=2'%i for i in [1,2,3]],'three observation cases')
require(len(names)==len(set(names))==tests['unique_existing_correctness_tests']==13 and tests['completed_observation_tests']==1
        and tests['observation_cases']==3 and tests['observations_are_not_repairs'],'tests versus observations')
cleanup=read('cleanup.json');require(len(cleanup['targets'])==2 and cleanup['total_removed_kib']==1270556,'cleanup scope')
require([x['path'] for x in cleanup['targets']]==pre['target_paths'] and all(x['initially_absent'] and not x['final_exists'] for x in cleanup['targets']),'owned cleanup')
require(cleanup['preserved_paths_before']==cleanup['preserved_paths_after'] and len(cleanup['preserved_paths_after'])==16
        and all(cleanup['preserved_paths_after'].values()) and cleanup['worktree_retained_due_prior_pinned_protection'],'preservation')
strict=read('delivery/openspec-strict.json');require(strict['head']==B and len(strict['runs'])==2,'strict scope')
for change,run in zip(['mm-pinned-dma-request-identity','poc-to-target-cutover'],strict['runs']):
    require(run['argv']==['openspec','validate',change,'--strict'] and run['rc']==0 and utc(run['start_utc'])<=utc(run['end_utc']),'strict validation')
    for stream in ['stdout','stderr']:require(sha((E/'delivery'/run[stream+'_file']).read_bytes())==run[stream+'_sha256'],'strict output')
scope=read('delivery/owned-scope.json');require(scope['baseline']==B and len(scope['owned_non_evidence_paths'])==7
        and all(p.startswith('openspec/changes/') for p in scope['owned_non_evidence_paths']) and not scope['implementation_changed'],'audit-only delivery')
owned={}
for p,x in scope['owned_file_blobs'].items():
    b=git('cat-file','blob',x['git_blob']);require(sha(b)==x['sha256'] and len(b)==x['bytes'],'owned blob');owned[p]=b
docs=read('delivery/document-checks.json')
for p,h in docs['input_sha256'].items():require(sha(owned[p] if p in owned else (E/'README.md').read_bytes())==h,'checked document')
require(docs['report_rows']['ids']==['I%02d'%i for i in range(1,13)] and docs['tasks']['unchecked_actual']==4
        and docs['tasks']['checked_actual']==0 and not docs['relative_markdown_links']['missing'],'documents')
report='openspec/changes/poc-to-target-cutover/reviews/20261003-mm-request-identity.md';task='openspec/changes/mm-pinned-dma-request-identity/tasks.md'
require(re.findall(r'^\| (I\d+) \|',owned[report].decode(),re.M)==docs['report_rows']['ids']
        and len(re.findall(r'^- \[ \]',owned[task].decode(),re.M))==4 and not re.search(r'^- \[[xX]\]',owned[task].decode(),re.M),'physical rows/tasks')
for x in read('delivery/shared-index-insertions.json')['entries']:
    expected=sources[x['path']].decode().replace(x['anchor'],x['insertion']+x['anchor'],1).encode()
    require(expected==owned[x['path']] and sha(expected)==x['staged_sha256'] and x['external_content_preserved'],'shared index isolation')
white=read('delivery/cached-check.json');require(white['authored_paths_check_rc']==0,'authored whitespace')
for x in white['raw_whitespace_exceptions']:
    require(sha((R/x['path']).read_bytes())==x['sha256'] and x['path'].endswith(tuple(c['saved'] for c in copies)),'raw whitespace only')
print(json.dumps(dict(ok=True,baseline=B,files_verified=len(entries),git_inputs_verified=18,commands_verified=4,
    existing_host_tests=13,current_behavior_observation_tests=1,observation_cases=3,review_rows=12,implementation_changed=False),ensure_ascii=False))
