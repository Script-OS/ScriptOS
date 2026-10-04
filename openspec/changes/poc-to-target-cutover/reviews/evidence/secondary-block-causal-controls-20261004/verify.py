#!/usr/bin/env python3
"""Verify retained bytes and recorded observations; never run guest/build/test."""
import argparse, hashlib, json, pathlib, re, zipfile

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[5]
def sha(raw): return hashlib.sha256(raw).hexdigest()
def fact(raw): return {'bytes': len(raw), 'sha256': sha(raw)}
def obj(name): return json.loads((HERE / name).read_text())
parser = argparse.ArgumentParser()
parser.add_argument('--current', action='store_true')
args = parser.parse_args()
manifest, idx, scope, pub = [obj(n) for n in ['manifest.json','index.json','scope.json','publication.json']]
for name, record in manifest['members'].items():
    assert fact((HERE / name).read_bytes()) == record, name
parent = ROOT / idx['parent_evidence']['path']
for name, record in idx['parent_evidence']['members'].items():
    assert fact((parent / name).read_bytes()) == record, name
pi = json.loads((parent / 'index.json').read_text())
assert idx['baseline_commit'] == pi['baseline_commit']
assert idx['final_snapshot_baseline_product_check'] == {'count': 55, 'all_match': True}
assert scope['actual_guest_runs'] == 3 and scope['service_blk_builds'] == 2
assert scope['host_helper_observations'] == 3 and scope['strict_commands'] == 2
assert scope['original_tasks_checked'] == scope['new_complete_normal_passes'] == 0
assert not any(scope[k] for k in ['peer_receipts_rerun','production_modified',
    'original_b_first_boot_root_cause_complete','status_only_fix_sufficient','formal_user_app_deps_acceptance'])
assert scope['original_binary_b2144_roundtrip_reproduced'] and scope['same_published_request_late_completion_observed']

with zipfile.ZipFile(HERE / 'bundle.zip') as z, zipfile.ZipFile(parent / 'sources.zip') as ps, zipfile.ZipFile(parent / 'products.zip') as pp:
    assert z.testzip() is None and sorted(z.namelist()) == sorted(idx['bundle_members'])
    for name, record in idx['bundle_members'].items():
        assert fact(z.read(name)) == record, name
    def json_member(name): return json.loads(z.read(name))
    def fields(name, kind='failed'):
        log = z.read(name + '/boot.log').decode()
        line = next(l for l in log.splitlines() if '[audit-blk] ' + kind + ' ' in l)
        result = {int(k): int(v,16) for k,v in re.findall(r'(\d+)=(0x[0-9a-f]+)', line)}
        assert len(result) == 32
        return result
    def sequence(name, markers):
        log = z.read(name + '/boot.log')
        cursor = 0
        for marker in markers:
            cursor = log.index(marker, cursor) + len(marker)
    for name, count in [('ready-restored',5),('late-observed',3),('original-control',5)]:
        record = json_member(name + '/observation.json')
        assert record['runner_actual_returncode'] == 143 and record['runner_status_before_cleanup'] is None
        assert record['source_baseline'] == idx['baseline_commit'] and record['exercise_steps_completed'] == count
        assert record['external_termination'] == 'SIGTERM owned process group after observation'
        assert not any(e.get('stdin_utf8') == 'exit\n' for e in record['events'])
        for filename, expected in record['captured_files'].items():
            actual = pi['products']['disk-common.img'] if filename == 'disk.img' else idx['bundle_members'][name+'/'+filename]
            assert actual == expected, (name,filename)
        assert b'block 2144 = InvalidArg (virtio I/O)' in z.read(name+'/boot.log')
        tools = json_member(name+'/tools.json')
        assert tools[0]['rc'] == 0 and 'version 11.1.1' in tools[0]['stdout']
    common = [b'ws: foreground switched to ws id 1', b'[B]sos:/> cmp /bin/cmp /disk/bin/cmp',
        b'cmp /bin/cmp /disk/bin/cmp -> identical', b'[B]sos:/> run hello', b'HELLO from package launch',
        b'ws: foreground switched to ws id 0', b'[A]sos:/> cmp /bin/cmp /disk/bin/cmp']
    roundtrip = common + [b'cmp /bin/cmp /disk/bin/cmp -> identical', b'ws: foreground switched to ws id 1',
        b'[B]sos:/> cmp /bin/cmp /disk/bin/cmp', b'block 2144 = InvalidArg (virtio I/O)',
        b'cmp /bin/cmp /disk/bin/cmp -> Store']
    for name in ['ready-restored','original-control']: sequence(name, roundtrip)
    sequence('late-observed', common + [b'block 2144 = InvalidArg (virtio I/O)', b'cmp /bin/cmp /disk/bin/cmp -> Store'])
    f = fields('ready-restored')
    assert f[0] == 2144 and f[1] == f[6] == 0x87810000 and f[2] == f[7] == 0x87810
    assert f[4] == f[5] == f[8] == 1 and f[9] == 0 and f[11] == 0xff and f[12] == 7
    assert f[17] == 0
    f = fields('late-observed')
    assert f[0] == 2144 and f[1] == f[6] == 0x85810000 and f[2] == f[7] == 0x85810
    assert f[5] == 1 and f[8] == 1 and f[9] == 0 and f[11] == 0xff and f[12] == 7
    assert f[15] == 13670 and f[16] == 1 and f[29] == 0
    assert f[17] == 1 and f[18] == 0x87810000 and f[19] == 0x87810
    assert f[21] == 0 and f[23] == 0xff and f[24] == 7 and f[27] == 13640
    assert f[28] == 0 and f[30] == 0xff and f[31] == 1039600
    assert b'[audit-blk]' not in z.read('original-control/boot.log')
    baseline_blk = pi['products']['baseline/target/riscv64gc-unknown-none-elf/release/service-blk']
    assert json_member('audit/restored-original-product.json')['artifact'] == baseline_blk
    assert fact(pp.read('baseline/target/riscv64gc-unknown-none-elf/release/service-blk')) == baseline_blk
    assert idx['disk_reference'] == pi['products']['disk-common.img']
    for name, factor, product in [('ready-restored','experimental-factor.json','product.json'),
                                   ('late-observed','late-observation-factor.json','late-product.json')]:
        f = json_member('audit/'+factor)
        expected = f.get('experimental_after_sha256',f.get('after_sha256'))
        assert sha(z.read('audit/'+name+'-source.rs')) == expected
        p = json_member('audit/'+product)
        assert fact(z.read('audit/'+name+'-service-blk.bin')) == {k:p[k] for k in ('bytes','sha256')}
    for name in ['build.json','late-build.json']:
        b = json_member('audit/'+name)
        assert b['rc'] == 0 and b['argv'][-2:] == ['--bin','service-blk']
    late = z.read('audit/late-observed-source.rs').decode()
    wait = late[late.index('if result.is_err() {'):late.index('        match result? {')]
    assert '1_000_000' in wait and '50_000_000usize' in wait
    assert not any(call in wait for call in ['self.enqueue(','self.kick(','self.recycle_queue(','mmio_write32('])
    assert z.read('diagnostic/service_blk.rs') == ps.read('diagnostic/crates/sos-services/src/bin/service_blk.rs')
    runner = z.read('private/crates/boot/run.sh')
    original = ps.read('baseline/crates/boot/run.sh')
    original = original.replace(b'listen=:18001', b'listen=:19014', 1)
    original = original.replace(b'    QEMU_STATUS=$?\n    QEMU_PID=\n',
        b'    QEMU_STATUS=$?\n    echo "AUDIT_QEMU_TERMINAL_STATUS=$QEMU_STATUS"\n    QEMU_PID=\n', 1)
    assert runner == original
    assert z.read('private/crates/boot/net_echo.py') == ps.read('baseline/crates/boot/net_echo.py').replace(b'PORT = 18001',b'PORT = 19014',1)
    strict = json_member('audit/strict-commands.json')
    assert len(strict) == 2 and all(c['rc'] == 0 and '--strict' in c['argv'] for c in strict)
    wd = json_member('stopped-child/diagnosis.json')
    assert wd['all_inputs_unchanged'] and wd['all_final_run_processes_gone']
    assert wd['head_stable_during_final_run'] and wd['head_advanced_since_freeze']
    assert len(wd['experiments']) == 3
    for run in wd['experiments']:
        parsed = run['parsed']
        assert run['returncode'] == 0 and ' T ' in parsed['ps_before']
        assert parsed['test_pid'] in parsed['jobs_pr'] and parsed['test_pid'] in parsed['jobs_p']
        assert parsed['owned_child_is_running'] == '1' and parsed['helper_rc'] == '0'
        assert parsed['test_alive_after_helper'] == '0'
        assert parsed['control_alive_before'] == parsed['control_alive_after'] == '1'
        assert parsed['second_test_wait_rc'] == '127' and parsed['control_wait_rc'] == '143'
        assert fact(z.read('stopped-child/'+run['runner_path']))['sha256'] == run['runner_source_sha256']
        for fragment in run['function_fragments']:
            assert fragment in run['runner_source']
            frozen = 'normal_retry.sh' if run['name'].startswith('normal-retry') else 'run.sh'
            assert fragment in z.read('stopped-child/inputs/crates/boot/'+frozen).decode()
    receipt = json_member('receipts/index.json')
    for commit, total in [('82821d3d',4),('a84ad953',5)]:
        change = 'legacy-assembler-inactive-consumer-reconciliation' if commit == '82821d3d' else 'legacy-net-dma-state-retention'
        tasks = z.read('receipts/'+commit+'/openspec/changes/'+change+'/tasks.md')
        assert tasks.count(b'- [x]') == total and b'- [ ]' not in tasks
    stack_tasks = z.read('receipts/150fe892/openspec/changes/kernel-stack-fact-reconciliation/tasks.md')
    assert b'- [x] 2.1' in stack_tasks and b'- [x] 2.2' in stack_tasks
    for rel, record in pub['owned_documents'].items():
        raw = z.read('publication/'+rel)
        assert fact(raw) == record and len(re.findall(r'^\| CB\d\d \|',raw.decode(),re.M)) == 18
        if args.current:
            assert fact((ROOT / rel).read_bytes()) == record
            for link in re.findall(r'\]\(([^)]+)\)',raw.decode()):
                if not link.startswith(('http:','https:','#')):
                    assert (ROOT / rel).parent.joinpath(link.split('#')[0]).exists(), link
    if args.current:
        for rel in ['crates/virtio-blk/src/lib.rs','crates/sos-services/src/bin/service_blk.rs','crates/sos-services/src/bin/service_mm.rs']:
            assert fact((ROOT / rel).read_bytes()) == pi['sources']['baseline/'+rel], rel
        for rel, record in pub['navigation'].items():
            text = (ROOT / rel).read_text()
            assert all(text.count(r['new']) == 1 for r in record['replacements'])
            assert all(text.count(r['text']) == 1 for r in record['insertions'])
print(json.dumps({'verified':True,'clauses':18,'new_guest_runs':3,'new_builds':2,'host_helper_observations':3,
    'complete_normal_passes':0,'original_b_first_boot_root_cause_complete':False,
    'limits':'Archived byte/record cross-check only; no test/build/guest rerun.'}))
