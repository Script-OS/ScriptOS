#!/usr/bin/env python3
"""Read-only verifier for package-catalog-20261003 evidence. Not run during assembly."""
import hashlib
import json
import pathlib
import re
import subprocess
import sys
from datetime import datetime

BASE = 'df308280d5d9e5c08e8d55580a9713a83f95dcde'
EVIDENCE = pathlib.Path(__file__).resolve().parent
ROOT = pathlib.Path(__file__).resolve().parents[6]
OWNED_TARGET = ROOT / 'target/package-catalog-audit-owned-cargo'
ERRORS = []

def check(ok, message):
    if not ok: ERRORS.append(message)

def sha(data): return hashlib.sha256(data).hexdigest()

def git_show(path):
    result = subprocess.run(['git','show',f'{BASE}:{path}'],cwd=ROOT,stdout=subprocess.PIPE,stderr=subprocess.PIPE)
    if result.returncode: raise ValueError(f'git show {BASE}:{path}: {result.stderr.decode(errors="replace")}')
    return result.stdout

def read_json(path): return json.loads(path.read_text(encoding='utf-8'))

def case_lines(stdout): return re.findall(r'^test (.+?) \.\.\. (ok|FAILED|ignored(?:,.*)?)$',stdout,re.M)

def declared_function(path, name):
    lines=git_show(path).splitlines(keepends=True)
    pattern=re.compile(rb'^\s*fn\s+'+re.escape(name.encode())+rb'\s*\(')
    for n,line in enumerate(lines,1):
        if pattern.match(line):
            attrs=[]; j=n-2
            while j>=0 and (lines[j].strip().startswith(b'#[',0) or not lines[j].strip()):
                if lines[j].strip(): attrs.append(lines[j].decode('utf-8','replace').strip())
                j-=1
            return n,list(reversed(attrs))
    return None

def source_for(command_index, full_name):
    if command_index == 1: return 'crates/shared/tests/package_catalog_service.rs'
    if command_index == 2: return 'crates/shared/tests/package_boot.rs'
    if command_index == 3: return 'crates/system-services/src/package_catalog_tests.rs'
    if command_index == 4: return 'crates/system-services/src/package_recovery_tests.rs'
    if command_index == 5: return 'crates/system-services/src/package_runtime_tests.rs'
    if command_index == 6:
        return ('crates/system-services/src/package_raw_durable_tests.rs' if '::durable_tests::' in full_name else 'crates/system-services/src/package_raw_tests.rs')
    if command_index == 7: return 'crates/system-services/src/assembler_catalog_tests.rs'
    return {8:'crates/packaging/tests/package_record.rs',9:'crates/packaging/tests/package_object_storage.rs',10:'crates/packaging/tests/package_publication.rs',11:'crates/packaging/tests/package_publication_durable.rs',12:'crates/packaging/tests/bootstrap_catalog.rs',13:'crates/packaging/tests/machine_provenance.rs',14:'crates/packaging/src/package_root_tests.rs'}.get(command_index)

def main():
    pre=read_json(EVIDENCE/'runs/pre-run.json')
    runfinal=read_json(EVIDENCE/'runs/runner-final.json')
    rawfinal=read_json(EVIDENCE/'runs/final.json')
    commands=read_json(EVIDENCE/'runs/commands.json')
    summary=read_json(EVIDENCE/'test-summary.json')
    cleanup=read_json(EVIDENCE/'runs/cleanup.json')
    initial_du=read_json(EVIDENCE/'runs/initial-target-du.meta.json')
    index=read_json(EVIDENCE/'input-index.json')

    check(pre.get('head')==BASE and runfinal.get('head_before')==BASE and runfinal.get('head_after')==BASE,
          'baseline HEAD mismatch in pre/final runner records')
    check(runfinal.get('source_sha256_before')==runfinal.get('source_sha256_after') and runfinal.get('source_sha256_unchanged') is True,
          'runner source hashes changed')
    check(pre.get('source_sha256')==runfinal.get('source_sha256_before'), 'pre-run and final source SHA maps differ')
    check(pre.get('target_initial_absent') is True and pre.get('target')==str(OWNED_TARGET), 'pre-run dedicated target absence/path mismatch')
    check(pre.get('commands')==[record.get('argv') for record in commands], 'pre-run selected argv list differs from commands.json')
    check(pre.get('command_count')==14, 'pre-run selected command count mismatch')
    check(cleanup.get('target')==str(OWNED_TARGET), 'cleanup target path mismatch')
    check(cleanup.get('rm_argv')==['rm','-rf',str(OWNED_TARGET)], 'cleanup command is not the exact owned target removal')
    check(cleanup.get('rm_rc')==0 and cleanup.get('after_absent') is True and not OWNED_TARGET.exists(), 'owned target cleanup/absence failure')
    check(initial_du.get('target_initial_absent') is True and initial_du.get('rc')!=0, 'initial du does not support the absent-target gate')
    check(cleanup.get('du_rc')==0 and cleanup.get('du_stdout','').startswith('702280\t'), 'cleanup du size is not the recorded 702280 KiB')

    check(index.get('baseline_commit')==BASE and index.get('entry_count')==len(index.get('entries',[])), 'input-index baseline/count mismatch')
    indexed={}
    for entry in index.get('entries',[]):
        path=entry.get('path')
        check(path not in indexed, f'duplicate input-index path: {path}')
        if path: indexed[path]=entry
        try: data=git_show(path)
        except (ValueError,TypeError) as exc: check(False,str(exc)); continue
        check(entry.get('sha256')==sha(data), f'input-index SHA mismatch: {path}')
        check(entry.get('bytes')==len(data), f'input-index length mismatch: {path}')
    for path,digest in pre.get('source_sha256',{}).items():
        check(digest is not None, f'null pre-run source SHA: {path}')
        check(path in indexed and indexed[path]['sha256']==digest, f'pre-run source missing/mismatched in input-index: {path}')

    check(len(commands)==14 and summary.get('command_count')==14, 'expected 14 commands')
    summarized={c['index']:c for c in summary.get('commands',[])}
    all_observed=[]; starts=[]; actual_rcs=[]
    for position,rec in enumerate(commands,1):
        ix=rec.get('index'); check(ix==position, f'commands.json index/order mismatch: {ix}')
        meta_path=EVIDENCE/'runs'/f'{position:02d}.meta.json'
        meta=read_json(meta_path)
        check(meta.get('argv')==rec.get('argv') and meta.get('env')==rec.get('env') and meta.get('rc')==rec.get('rc'), f'per-command metadata disagrees at {position}')
        check(rec.get('cwd')==str(ROOT), f'cwd mismatch command {position}')
        check(rec.get('env') == {'CARGO_TARGET_DIR': str(OWNED_TARGET), 'RUST_MIN_STACK': '67108864'},
              f'allowlist build environment mismatch command {position}')
        try:
            start=datetime.fromisoformat(rec['utc_start']); end=datetime.fromisoformat(rec['utc_end'])
            check(start.tzinfo is not None and end.tzinfo is not None and start<=end, f'UTC order invalid command {position}')
            starts.append((start,end))
        except (KeyError,ValueError): check(False, f'UTC fields invalid command {position}')
        out_path=EVIDENCE/'runs'/rec.get('stdout_file','')
        err_path=EVIDENCE/'runs'/rec.get('stderr_file','')
        check(out_path.is_file() and err_path.is_file(), f'raw stream missing command {position}')
        if not out_path.is_file() or not err_path.is_file(): continue
        out_bytes=out_path.read_bytes(); err_bytes=err_path.read_bytes()
        check(sha(out_bytes)==rec.get('stdout_sha256') and sha(err_bytes)==rec.get('stderr_sha256'), f'raw stream SHA mismatch command {position}')
        check(sha(out_bytes)==meta.get('stdout_sha256') and sha(err_bytes)==meta.get('stderr_sha256'), f'per-command raw SHA metadata mismatch command {position}')
        check(rec.get('rc')==0, f'command {position} RC is not zero')
        actual_rcs.append(rec['rc'])
        actual=case_lines(out_bytes.decode('utf-8','replace'))
        claim=meta.get('actual_tests',[])
        check(actual==[(x['name'],x['status']) for x in claim], f'per-command test names differ from raw stdout command {position}')
        summary_command=summarized.get(position)
        check(summary_command is not None, f'test-summary missing command {position}')
        if summary_command:
            check(summary_command.get('argv')==rec.get('argv') and summary_command.get('rc')==rec.get('rc'), f'test-summary command facts mismatch {position}')
            check(summary_command.get('utc_start')==rec.get('utc_start') and summary_command.get('utc_end')==rec.get('utc_end'), f'test-summary command times mismatch {position}')
            check([(x['name'],x['status']) for x in summary_command.get('tests',[])]==actual, f'test-summary names/status differ from raw stdout command {position}')
            check([{k:v for k,v in x.items() if k != 'command'} for x in summary_command.get('tests',[])] == claim,
                  f'test-summary source facts differ from original per-command metadata {position}')
        for test in claim:
            full=test['name']; short=full.rsplit('::',1)[-1]; source=source_for(position,full)
            check(source is not None, f'no source map for {full}')
            if source is None: continue
            loc=declared_function(source,short)
            check(loc is not None, f'#[test] declaration not found in baseline: {source}::{short}')
            reported=test.get('source')
            if loc:
                line,attrs=loc
                check(reported is not None and reported.get('file')==source and reported.get('fn_line')==line,
                      f'runner source location differs from baseline declaration: {full}')
                check(reported is not None and reported.get('attributes_above_fn')==attrs,
                      f'runner attributes differ from baseline declaration: {full}')
                check('#[test]' in attrs, f'baseline declaration is not marked #[test]: {full}')
                if test['status'].startswith('ignored'):
                    check(any(a.startswith('#[ignore') for a in attrs), f'ignored baseline #[ignore] missing: {full}')
                else:
                    check(not any(a.startswith('#[ignore') for a in attrs), f'nonignored case is #[ignore]: {full}')
            all_observed.append(test)
    for left,right in zip(starts,starts[1:]): check(left[1]<=right[0], 'command UTC intervals overlap or are out of order')
    runner_commands=runfinal.get('commands',[])
    check(len(runner_commands)==len(commands), 'runner-final command count differs from commands.json')
    for left,right in zip(runner_commands,commands):
        for key in ('index','argv','cwd','env','utc_start','utc_end','rc','stdout_file','stderr_file','stdout_sha256','stderr_sha256'):
            check(left.get(key)==right.get(key), f'runner-final and commands.json differ at command {right.get("index")}: {key}')

    passed=[t['name'] for t in all_observed if t['status']=='ok']
    ignored=[t for t in all_observed if t['status'].startswith('ignored')]
    check(rawfinal.get('head_before') == rawfinal.get('head_after') == BASE,
          'original final HEAD differs from baseline')
    check(rawfinal.get('source_sha256_before') == rawfinal.get('source_sha256_after') == pre.get('source_sha256'),
          'original final source SHA differs from pre-run')
    check(rawfinal.get('command_count') == 14 and rawfinal.get('passed') == 142
          and rawfinal.get('failed') == 0 and rawfinal.get('ignored') == 1,
          'original final test counts differ from raw output')
    check(len(set(passed))==142 and len(passed)==142, 'actual stdout passed tests are not 142 unique')
    check(len(ignored)==1, 'expected exactly one ignored test')
    check(not any(t['status']=='FAILED' for t in all_observed), 'a test failed')
    check(summary.get('observed_unique_passed_count')==142 and summary.get('observed_ignored_count')==1, 'test summary counts disagree')
    if ignored:
        item=ignored[0]
        check(item['name']=='package_root::tests::formal_package_elf_is_checked_when_explicitly_supplied', 'ignored test name mismatch')
        check('SCRIPTOS_FORMAL_PACKAGE_ELF' in item['status'], 'ignored output reason missing')
        check(summary.get('formal_elf_policy','').find('environment variable was not collected')>=0,
              'formal ELF boundary inaccurately claims environment state')
    cut='verified 606 raw write/flush crash snapshots plus RecoverOpen remounts'
    check(cut in (EVIDENCE/'runs/11.stderr').read_text(errors='replace'), '606 snapshot stderr observation missing')
    check(summary.get('durable_publication_observation',{}).get('raw_stderr_line')==cut and summary.get('durable_publication_observation',{}).get('snapshots')==606,
          '606 snapshot summary mismatch')
    check(summary.get('execution_class')=='host Cargo tests only' and summary.get('guest_or_qemu_execution') is False,
          'host/guest evidence boundary missing')

    for source,dest in [
      ('docs/interfaces/service-protocols/package-catalog-v1.0.md','originals/package-catalog-v1.0.md'),
      ('docs/architecture/storage/immutable-package-store.md','originals/immutable-package-store.md'),
      ('docs/interfaces/storage-formats/bootstrap-package-catalog-v1.0.md','originals/bootstrap-package-catalog-v1.0.md')]:
        check((EVIDENCE/dest).read_bytes()==git_show(source), f'original baseline bytes differ: {dest}')
    slice_index=read_json(EVIDENCE/'source_slices/index.json')
    check(slice_index.get('baseline')==BASE, 'source slice baseline mismatch')
    for item in slice_index.get('slices',[]):
        source=git_show(item['path']); lines=source.splitlines(keepends=True)
        actual=b''.join(lines[item['start_line']-1:item['end_line']]); saved=(EVIDENCE/item['dest']).read_bytes()
        check(actual==saved, f"source slice differs from baseline: {item['dest']}")
        check(len(saved)==item['bytes'] and sha(saved)==item['sha256'], f"source slice digest/length mismatch: {item['dest']}")

    manifest_path=EVIDENCE/'manifest.json'
    check(manifest_path.is_file(), 'root-frozen manifest.json is not present yet')
    if manifest_path.is_file():
        manifest=read_json(manifest_path)
        check(manifest.get('input_head')==BASE, 'manifest input_head mismatch')
        manifest_files=manifest.get('files',[])
        paths=[item.get('path') for item in manifest_files]
        check(manifest.get('file_count')==len(manifest_files), 'manifest file_count mismatch')
        check(len(paths)==len(set(paths)), 'duplicate manifest paths')
        actual_paths={str(p.relative_to(EVIDENCE)) for p in EVIDENCE.rglob('*') if p.is_file() and p!=manifest_path}
        check(set(paths)==actual_paths, 'manifest does not exactly cover all delivered regular files')
        for item in manifest_files:
            path=item.get('path'); file=EVIDENCE/path if path else None
            if not file or not file.is_file(): check(False, f'manifest path missing: {path}'); continue
            data=file.read_bytes()
            check(item.get('bytes')==len(data) and item.get('sha256')==sha(data), f'manifest bytes/SHA mismatch: {path}')

    if ERRORS:
        print('FAIL')
        for error in ERRORS: print('- '+error)
        return 1
    print(json.dumps({'ok':True,'baseline':BASE,'commands':14,'unique_passed':142,'ignored':1,'manifest_files':manifest['file_count']},indent=2))
    return 0

if __name__=='__main__': sys.exit(main())
