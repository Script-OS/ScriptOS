import datetime, hashlib, json, pathlib, subprocess, time

ROOT = pathlib.Path('/Users/lordcasser/workspace/projects/ScriptOS')
OUT = ROOT / 'target/os-review-20261003/net-runtime-observation'
CACHE = ROOT / 'target/os-review-20261003/net-runtime-pinned-cargo'
RUSTC = '/Users/lordcasser/.rustup/toolchains/stable-aarch64-apple-darwin/bin/rustc'
CARGO = '/Users/lordcasser/.rustup/toolchains/stable-aarch64-apple-darwin/bin/cargo'
def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()
def run(label, argv):
    begin = datetime.datetime.now(datetime.timezone.utc).isoformat()
    start = time.monotonic()
    result = subprocess.run(argv, cwd=ROOT, capture_output=True, timeout=60)
    (OUT / (label+'.stdout')).write_bytes(result.stdout)
    (OUT / (label+'.stderr')).write_bytes(result.stderr)
    return {'label':label,'argv':argv,'cwd':str(ROOT),'utc_start':begin,
            'elapsed_seconds':time.monotonic()-start,'rc':result.returncode,
            'stdout':label+'.stdout','stderr':label+'.stderr',
            'stdout_sha256':sha(OUT/(label+'.stdout')),
            'stderr_sha256':sha(OUT/(label+'.stderr'))}

baseline = json.loads((ROOT/'target/os-review-20261003/net-runtime-root/baseline.json').read_text())
pre = {p:sha(ROOT/p) for p in baseline['inputs']}
assert pre == baseline['inputs']
rlibs = sorted((CACHE/'debug/deps').glob('libnet-*.rlib'))
assert len(rlibs)==1
rlib = rlibs[0]
meta = {'baseline_head':baseline['head'],'input_sha256_before':pre,
        'source_sha256':sha(OUT/'observer.rs'),'rlib':str(rlib),
        'rlib_sha256':sha(rlib),'rlib_bytes':rlib.stat().st_size,
        'environment':'Inherited local process environment; none of its secret values is published. No overrides for these direct rustc/program commands.',
        'scope':'Owned 2MiB host backing and MMIO-like arrays; links unchanged net rlib. Source-derived initialization sequence separately tagged; no service binary, QEMU, device or network run.',
        'runs':[]}
for label, argv in [
    ('cargo-version',[CARGO,'--version']),('rustc-version',[RUSTC,'--version','--verbose']),
    ('link',[RUSTC,'--edition=2021',str(OUT/'observer.rs'),'--extern','net='+str(rlib),'-L','dependency='+str(CACHE/'debug/deps'),'-o',str(OUT/'observer')]),
    ('observe',[str(OUT/'observer')])]:
    result=run(label,argv);meta['runs'].append(result)
    (OUT/'execution.json').write_text(json.dumps(meta,indent=2)+'\n')
    if result['rc'] != 0: raise SystemExit(result['rc'])
meta['input_sha256_after']={p:sha(ROOT/p) for p in baseline['inputs']}
assert meta['input_sha256_after']==pre
meta['binary_sha256']=sha(OUT/'observer')
meta['binary_bytes']=(OUT/'observer').stat().st_size
(OUT/'execution.json').write_text(json.dumps(meta,indent=2)+'\n')
observations=[json.loads(line) for line in (OUT/'observe.stdout').read_text().splitlines()]
assert len(observations)==14
(OUT/'observations.json').write_text(json.dumps(observations,indent=2)+'\n')
print(json.dumps({'observations':len(observations),'all_runs_rc':0,'binary_bytes':meta['binary_bytes']}))
