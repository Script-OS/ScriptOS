#!/usr/bin/env python3
"""Synthetic-only unit tests for the pure SYSTEM9 restart parent validator.

No guest, build, producer, or historical evidence mutation occurs here. The valid
fixture uses twelve tiny regular files and synthetic source/artifact identities.
"""
import argparse
import copy
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import stat
import sys
import tempfile
import unittest
from unittest import mock

sys.dont_write_bytecode = True
DEFAULT_HELPER = Path(__file__).with_name('verify-formal-m1-system-qemu.py')


def load_helper(path):
    spec = importlib.util.spec_from_file_location('system9_restart_helper', path)
    if spec is None or spec.loader is None:
        raise RuntimeError(f'cannot load helper: {path}')
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    if not callable(getattr(module, 'validate_restart', None)):
        raise RuntimeError('selected helper has no validate_restart(previous, receipt_sha256, current)')
    return module


def sha_bytes(value):
    return hashlib.sha256(value).hexdigest()


def file_fact(path):
    path = Path(path)
    data = path.read_bytes()
    return {'path': str(path.resolve()), 'bytes': len(data), 'sha256': sha_bytes(data),
            'mode': stat.S_IMODE(path.stat().st_mode)}


def write_json(path, value):
    Path(path).write_text(json.dumps(value, indent=2) + '\n')


def receipt_pin(path):
    return sha_bytes(Path(path).read_bytes())



class RestartFixture:
    """Minimal valid prior-output directory and its current watched baseline."""
    def __init__(self, parent):
        self.root = Path(parent)
        self.previous = self.root / 'prior-pass'
        self.assets = self.root / 'producer'
        self.root.mkdir(parents=True, exist_ok=True)
        self.previous.mkdir()
        self.assets.mkdir()
        self.roles = tuple(HELPER.SYSTEM_ROLES)
        self.digests = {role: f'{role:064x}' for role in self.roles}
        self.expected_roots = [[role, self.digests[role]] for role in self.roles]
        self._write_assets()
        self.config = {'digests': {str(role): self.digests[role] for role in self.roles}}
        write_json(self.previous / 'observer-config.json', self.config)
        self.current = self._current_baseline()
        self.before = {**copy.deepcopy(self.current), 'frozen_code': self._frozen_facts()}
        self.after = copy.deepcopy(self.before)
        write_json(self.previous / 'inputs-before.json', self.before)
        write_json(self.previous / 'inputs-after.json', self.after)
        self.request = {
            'scope': 'M1 SYSTEM root Ready command/reply observation only',
            'tool_versions': {'qemu': 'synthetic-qemu', 'gdb': 'synthetic-gdb', 'nm': 'synthetic-nm'},
            'producer_artifacts': self.current['producer_artifacts'],
            'source_sha256': self.current['artifacts_source_sha256'],
            'system_root_count_from_include': len(self.roles),
            'expected_roots': copy.deepcopy(self.expected_roots),
            'producer_receipts': {'system-test': {'sha256': '4' * 64}},
            'qemu_argv': ['qemu', '-drive', str(self.previous / 'run.raw')],
            'gdb_argv': ['gdb', '-x', str(self.previous / 'observe.gdb')],
            'timeout_seconds': 300,
            'inputs_before_sha256': sha_bytes(json.dumps(self.before, sort_keys=True).encode()),
            'startup_image': 'producer',
            'restart_from': None,
            'restart_receipt_sha256': None,
            'run_raw_before': file_fact(self.asset_paths['raw']),
        }
        write_json(self.previous / 'request.json', self.request)
        receipt = {
            **self.request,
            'result': 'PASS', 'gdb_returncode': 0, 'timed_out': False,
            'inputs_stable': True, 'qemu_exited_before_cleanup': None,
            'qemu_pid': 1234, 'qemu_returncode': 0, 'elapsed_seconds': 1.25,
            'verdict_error': None, 'events': self.events(),
            'run_raw_after': file_fact(self.previous / 'run.raw'),
        }
        write_json(self.previous / 'receipt.json', receipt)
        write_json(self.previous / 'observer-config.json', self.config)
        self.write_events(receipt['events'])
        (self.previous / 'gdb.log').write_text('synthetic log\nM1_SYSTEM_POST_COMMIT_PASS\n')

    def _write_assets(self):
        self.asset_paths = {}
        for name, payload in {
            'raw': b'synthetic producer raw seed', 'boot': b'boot-image',
            'kernel': b'kernel-image', 'firmware': b'firmware-image',
            'manifest': b'machine-manifest',
        }.items():
            path = self.assets / name
            path.write_bytes(payload)
            self.asset_paths[name] = path
        self.system_elves = {}
        for role in self.roles:
            path = self.assets / f'system-{role}.elf'
            path.write_bytes(f'ELF-{role}'.encode())
            self.system_elves[str(role)] = file_fact(path)
        self.bound_inputs = {}
        for index in range(67):
            path = self.assets / f'bound-{index:02}.input'
            path.write_bytes(f'producer-bound-{index}'.encode())
            self.bound_inputs[str(path.resolve())] = file_fact(path)
        self.tools = {}
        for name in ('qemu', 'gdb', 'nm'):
            path = self.assets / f'tool-{name}'
            path.write_bytes(f'{name} test executable identity'.encode())
            self.tools[name] = file_fact(path)
        (self.previous / 'run.raw').write_bytes(b'synthetic stopped guest disk bytes')
        (self.previous / 'observe.gdb').write_text('synthetic GDB command file\n')
        (self.previous / 'qemu.log').write_text('synthetic QEMU log\n')
        (self.previous / 'gdb.log').write_text('synthetic GDB log\n')
        (self.previous / 'observer.py').write_bytes(HELPER.OBSERVER.encode())
        (self.previous / 'verify-formal-m1-system-qemu.py').write_bytes(HELPER_PATH.read_bytes())

    def _current_baseline(self):
        return {
            'artifacts_source_sha256': 'a' * 64,
            'raw': file_fact(self.asset_paths['raw']),
            'boot': file_fact(self.asset_paths['boot']),
            'kernel': file_fact(self.asset_paths['kernel']),
            'firmware': file_fact(self.asset_paths['firmware']),
            'manifest': file_fact(self.asset_paths['manifest']),
            'system_elves': self.system_elves,
            'current_scoped_sources': {
                f'synthetic/source-{index:03}.rs': {'bytes': 20, 'sha256': f'{index + 1:064x}'}
                for index in range(633)
            },
            'bound_producer_inputs': self.bound_inputs,
            'tools': self.tools,
            'producer_artifacts': str(self.assets.resolve()),
            'expected_roots': copy.deepcopy(self.expected_roots),
        }

    def _frozen_facts(self):
        return {
            'verifier': file_fact(self.previous / 'verify-formal-m1-system-qemu.py'),
            'observer': file_fact(self.previous / 'observer.py'),
            'config': file_fact(self.previous / 'observer-config.json'),
            'gdb_commands': file_fact(self.previous / 'observe.gdb'),
        }

    def events(self):
        events = [{'type': 'kernel_placement', 'base': 0x100000}]
        for index, role in enumerate(self.roles):
            frame = 0x2000 + index * 0x100
            pc = 0x8000 + index * 4
            events.extend([
                {'type': 'ready_request', 'role': role, 'digest': self.digests[role],
                 'canonical': True, 'frame': frame, 'sepc_before': pc},
                {'type': 'ready_reply', 'role': role, 'status': 0, 'canonical': True,
                 'frame': frame, 'sepc_before': pc, 'sepc_after': pc + 4},
            ])
        events.extend([{'type': 'post_nine_restore'}, {'type': 'finish'}])
        return events

    def write_events(self, events):
        (self.previous / 'events.jsonl').write_text(''.join(
            json.dumps(event, separators=(',', ':')) + '\n' for event in events))

    def receipt(self):
        return json.loads((self.previous / 'receipt.json').read_text())

    def request_data(self):
        return json.loads((self.previous / 'request.json').read_text())

    def pin(self):
        return receipt_pin(self.previous / 'receipt.json')

    def rewrite_receipt(self, mutator, rewrite_events_file=False):
        receipt = self.receipt()
        mutator(receipt)
        write_json(self.previous / 'receipt.json', receipt)
        if rewrite_events_file and 'events' in receipt:
            self.write_events(receipt['events'])
        return self.pin()

    def rewrite_inputs(self, before=None, after=None, update_request_hash=False):
        self.before = before if before is not None else json.loads((self.previous / 'inputs-before.json').read_text())
        self.after = after if after is not None else json.loads((self.previous / 'inputs-after.json').read_text())
        write_json(self.previous / 'inputs-before.json', self.before)
        write_json(self.previous / 'inputs-after.json', self.after)
        if update_request_hash:
            req = self.request_data()
            req['inputs_before_sha256'] = sha_bytes(json.dumps(self.before, sort_keys=True).encode())
            write_json(self.previous / 'request.json', req)
            receipt = self.receipt()
            receipt['inputs_before_sha256'] = req['inputs_before_sha256']
            write_json(self.previous / 'receipt.json', receipt)
        return self.pin()

    def disk_tree_facts(self):
        return {p.name: file_fact(p) for p in sorted(self.previous.iterdir())}


def invoke(fixture, current=None, pin=None):
    return HELPER.validate_restart(fixture.previous,
        fixture.pin() if pin is None else pin,
        fixture.current if current is None else current)


class ValidateRestartTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix='f1-restart-test-')
        self.addCleanup(self.temp.cleanup)
        self.fx = RestartFixture(Path(self.temp.name))

    def test_valid_synthetic_parent_and_copy_leave_all_parent_files_unchanged(self):
        self.assertEqual(len(self.fx.request_data()), 15)
        self.assertEqual(len(self.fx.receipt()), 26)
        before = self.fx.disk_tree_facts()
        seed, parent_inputs = invoke(self.fx)
        self.assertEqual(seed, (self.fx.previous / 'run.raw').resolve())
        self.assertEqual(len(parent_inputs), 12)
        seed_fact = file_fact(seed)
        copy_path = Path(self.temp.name) / 'restart-output' / 'run.raw'
        copy_path.parent.mkdir()
        HELPER.copy_run_disk(seed, copy_path, parent_inputs[str(seed)])
        self.assertEqual(file_fact(seed), seed_fact)
        copy_fact = file_fact(copy_path)
        self.assertNotEqual(copy_fact['path'], seed_fact['path'])
        self.assertEqual({k: copy_fact[k] for k in ('bytes', 'sha256', 'mode')},
                         {k: seed_fact[k] for k in ('bytes', 'sha256', 'mode')})
        self.assertEqual(self.fx.disk_tree_facts(), before)
        self.assertEqual(file_fact(self.fx.asset_paths['raw']), self.fx.current['raw'])

    def test_seed_change_between_validation_and_copy_rejects_before_copy(self):
        seed, parent_inputs = invoke(self.fx)
        copy_path = Path(self.temp.name) / 'refused-copy.raw'
        seed.write_bytes(b'changed after validation returned')
        with self.assertRaises(ValueError):
            HELPER.copy_run_disk(seed, copy_path, parent_inputs[str(seed)])
        self.assertFalse(copy_path.exists())

    def test_pre_qemu_parent_snapshot_rejects_added_removed_or_nonregular_members(self):
        for change in ('added', 'removed', 'symlink', 'directory'):
            with self.subTest(change=change):
                fx = RestartFixture(Path(self.temp.name) / ('pre-qemu-' + change))
                _, expected = invoke(fx)
                self.assertEqual(HELPER.validate_restart_snapshot(fx.previous.resolve(), expected), expected)
                path = fx.previous / 'qemu.log'
                if change == 'added':
                    (fx.previous / 'extra.txt').write_text('late member')
                else:
                    path.unlink()
                    if change == 'symlink': path.symlink_to(fx.assets / 'raw')
                    if change == 'directory': path.mkdir()
                with mock.patch.object(HELPER, 'fact') as fact_call:
                    with self.assertRaises(ValueError):
                        HELPER.validate_restart_snapshot(fx.previous.resolve(), expected)
                    fact_call.assert_not_called()

    def test_pre_qemu_parent_snapshot_rejects_changed_bytes_or_mode(self):
        for change in ('bytes', 'mode'):
            with self.subTest(change=change):
                fx = RestartFixture(Path(self.temp.name) / ('pre-qemu-' + change))
                _, expected = invoke(fx)
                path = fx.previous / 'qemu.log'
                if change == 'bytes': path.write_text('late changed bytes')
                else: path.chmod(0o600)
                with self.assertRaises(ValueError):
                    HELPER.validate_restart_snapshot(fx.previous.resolve(), expected)

    def test_seed_change_after_valid_fact_is_not_adopted_by_later_capture(self):
        seed = self.fx.previous / 'run.raw'
        original_fact = HELPER.fact
        changed = False

        def fact_then_change(path):
            nonlocal changed
            result = original_fact(path)
            if Path(path).resolve() == seed.resolve() and not changed:
                seed.write_bytes(b'changed after a valid seed fact was returned')
                changed = True
            return result

        try:
            with mock.patch.object(HELPER, 'fact', side_effect=fact_then_change):
                with self.assertRaises(ValueError): invoke(self.fx)
        finally:
            self.assertTrue(changed, 'the deterministic seed hook must actually execute')

    def test_receipt_change_after_pinned_read_is_not_parsed_as_new_authority(self):
        path = self.fx.previous / 'receipt.json'
        pin = self.fx.pin()
        original_read = Path.read_bytes
        changed = False

        def read_then_change(candidate):
            nonlocal changed
            result = original_read(candidate)
            if candidate.resolve() == path.resolve() and not changed:
                receipt = json.loads(result)
                receipt['elapsed_seconds'] += 100
                write_json(path, receipt)
                changed = True
            return result

        try:
            with mock.patch.object(Path, 'read_bytes', new=read_then_change):
                with self.assertRaises(ValueError): invoke(self.fx, pin=pin)
        finally:
            self.assertTrue(changed, 'the deterministic receipt hook must actually execute')

    def test_wrong_and_malformed_receipt_pins_reject(self):
        pin = self.fx.pin()
        wrong = ('0' if pin[0] != '0' else '1') + pin[1:]
        with self.assertRaises(ValueError): invoke(self.fx, pin=wrong)
        for malformed in ('', 'x' * 64, pin.upper(), pin[:-1]):
            with self.subTest(pin=malformed[:8]), self.assertRaises(ValueError):
                invoke(self.fx, pin=malformed)

    def test_each_prior_pass_gate_rejects(self):
        mutations = {
            'result': lambda r: r.update(result='FAIL'),
            'gdb nonzero': lambda r: r.update(gdb_returncode=1),
            'gdb bool': lambda r: r.update(gdb_returncode=False),
            'timeout': lambda r: r.update(timed_out=True),
            'unstable': lambda r: r.update(inputs_stable=False),
            'early qemu': lambda r: r.update(qemu_exited_before_cleanup=0),
            'verdict error': lambda r: r.update(verdict_error='synthetic error'),
        }
        for label, mutate in mutations.items():
            with self.subTest(label=label):
                fx = RestartFixture(Path(self.temp.name) / label.replace(' ', '-'))
                pin = fx.rewrite_receipt(mutate)
                with self.assertRaises(ValueError): invoke(fx, pin=pin)

    def test_missing_required_receipt_state_rejects(self):
        for key in ('result', 'gdb_returncode', 'timed_out', 'inputs_stable',
                    'qemu_exited_before_cleanup', 'verdict_error'):
            with self.subTest(key=key):
                fx = RestartFixture(Path(self.temp.name) / ('missing-' + key))
                pin = fx.rewrite_receipt(lambda r, key=key: r.pop(key))
                with self.assertRaises(ValueError): invoke(fx, pin=pin)

    def test_request_receipt_disagreement_rejects(self):
        pin = self.fx.rewrite_receipt(lambda r: r.update(scope='different scope'))
        with self.assertRaises(ValueError): invoke(self.fx, pin=pin)

    def test_exact_request_and_final_receipt_fields_reject_missing_or_extra_keys(self):
        request_fields = ('scope', 'tool_versions', 'producer_artifacts', 'source_sha256',
                          'system_root_count_from_include', 'expected_roots', 'producer_receipts',
                          'qemu_argv', 'gdb_argv', 'timeout_seconds', 'inputs_before_sha256',
                          'startup_image', 'restart_from', 'restart_receipt_sha256', 'run_raw_before')
        final_fields = ('qemu_pid', 'gdb_returncode', 'timed_out', 'qemu_exited_before_cleanup',
                        'qemu_returncode', 'elapsed_seconds', 'inputs_stable', 'verdict_error',
                        'events', 'run_raw_after', 'result')
        for key in request_fields:
            with self.subTest(missing_request_key=key):
                fx = RestartFixture(Path(self.temp.name) / ('missing-request-' + key))
                request, receipt = fx.request_data(), fx.receipt()
                request.pop(key)
                receipt.pop(key)
                write_json(fx.previous / 'request.json', request)
                write_json(fx.previous / 'receipt.json', receipt)
                with self.assertRaises(ValueError): invoke(fx, pin=fx.pin())
        for key in final_fields:
            with self.subTest(missing_receipt_key=key):
                fx = RestartFixture(Path(self.temp.name) / ('missing-final-' + key))
                receipt = fx.receipt()
                receipt.pop(key)
                write_json(fx.previous / 'receipt.json', receipt)
                with self.assertRaises(ValueError): invoke(fx, pin=fx.pin())
        for label, extra in (('request-extra', 'request'), ('receipt-extra', 'receipt')):
            with self.subTest(label=label):
                fx = RestartFixture(Path(self.temp.name) / ('schema-' + label))
                request = fx.request_data()
                receipt = fx.receipt()
                if extra == 'request':
                    request['unreviewed'] = 1
                else:
                    receipt['unreviewed'] = 1
                write_json(fx.previous / 'request.json', request)
                write_json(fx.previous / 'receipt.json', receipt)
                with self.assertRaises(ValueError): invoke(fx, pin=fx.pin())

    def test_required_current_producer_and_root_fields_reject_when_missing(self):
        for key in ('producer_artifacts', 'artifacts_source_sha256', 'expected_roots'):
            with self.subTest(key=key):
                current = copy.deepcopy(self.fx.current)
                current.pop(key)
                with self.assertRaises((ValueError, KeyError)):
                    invoke(self.fx, current=current)

    def test_before_hash_drift_and_after_drift_reject(self):
        before = copy.deepcopy(self.fx.before)
        after = copy.deepcopy(before)
        before['artifacts_source_sha256'] = 'b' * 64
        after['artifacts_source_sha256'] = 'b' * 64
        # Current must equal the changed snapshot so rejection exercises canonical request hash.
        current = copy.deepcopy(self.fx.current)
        current['artifacts_source_sha256'] = 'b' * 64
        pin = self.fx.rewrite_inputs(before, after)
        with self.assertRaises(ValueError): invoke(self.fx, current=current, pin=pin)

        fx = RestartFixture(Path(self.temp.name) / 'after-drift')
        after = copy.deepcopy(fx.after)
        after['artifacts_source_sha256'] = 'c' * 64
        pin = fx.rewrite_inputs(after=after)
        with self.assertRaises(ValueError): invoke(fx, pin=pin)

    def test_current_producer_source_and_artifact_baseline_mismatches_reject(self):
        changes = {
            'artifacts_source_sha256': lambda c: c.update(artifacts_source_sha256='d' * 64),
            'raw': lambda c: c['raw'].update(sha256='e' * 64),
            'raw path': lambda c: c['raw'].update(path=str(self.fx.assets / 'other-raw')),
            'raw mode': lambda c: c['raw'].update(mode=0o600),
            'boot': lambda c: c['boot'].update(bytes=c['boot']['bytes'] + 1),
            'kernel': lambda c: c['kernel'].update(mode=0o600),
            'firmware': lambda c: c['firmware'].update(sha256='f' * 64),
            'manifest': lambda c: c['manifest'].update(path=str(self.fx.assets / 'other-manifest')),
            'system ELF': lambda c: c['system_elves']['1'].update(sha256='1' * 64),
            'source 633': lambda c: c['current_scoped_sources'].pop('synthetic/source-000.rs'),
            'bound input': lambda c: c['bound_producer_inputs'].pop(next(iter(c['bound_producer_inputs']))),
            'tool': lambda c: c['tools']['qemu'].update(sha256='2' * 64),
            'producer directory': lambda c: c.update(producer_artifacts=str(self.fx.root / 'other-producer')),
            'root facts': lambda c: c['expected_roots'][0].__setitem__(1, '3' * 64),
        }
        for label, mutate in changes.items():
            with self.subTest(label=label):
                current = copy.deepcopy(self.fx.current)
                mutate(current)
                with self.assertRaises((ValueError, KeyError)): invoke(self.fx, current=current)

    def test_self_consistent_changed_config_events_and_receipt_roots_reject_current_root_mismatch(self):
        fx = self.fx
        config = json.loads((fx.previous / 'observer-config.json').read_text())
        changed = '9' * 64
        config['digests']['1'] = changed
        write_json(fx.previous / 'observer-config.json', config)
        events = fx.events()
        events[1]['digest'] = changed
        receipt = fx.receipt()
        receipt['events'] = events
        changed_roots = copy.deepcopy(receipt['expected_roots'])
        changed_roots[0][1] = changed
        receipt['expected_roots'] = changed_roots
        request = fx.request_data()
        request['expected_roots'] = changed_roots
        write_json(fx.previous / 'request.json', request)
        write_json(fx.previous / 'receipt.json', receipt)
        fx.write_events(events)
        with self.assertRaises(ValueError): invoke(fx, pin=fx.pin())

    def test_strict_event_pc_and_shape_residue_reject_even_when_receipt_and_jsonl_match(self):
        for label, mutate in (
            ('wrong-pc-advance', lambda e: e[2].update(sepc_after=e[2]['sepc_after'] + 4)),
            ('unknown-field', lambda e: e[1].update(private_guess=1)),
            ('partial', lambda e: e.pop()),
        ):
            with self.subTest(label=label):
                fx = RestartFixture(Path(self.temp.name) / label)
                receipt = fx.receipt()
                events = receipt['events']
                mutate(events)
                pin = fx.rewrite_receipt(lambda r: r.update(events=events), rewrite_events_file=True)
                with self.assertRaises(ValueError): invoke(fx, pin=pin)

    def test_events_jsonl_receipt_mismatch_rejects(self):
        with (self.fx.previous / 'events.jsonl').open('a') as stream:
            stream.write('{"type":"finish"}\n')
        with self.assertRaises(ValueError): invoke(self.fx)

    def test_actual_seed_bytes_path_or_mode_mismatch_rejects(self):
        fx = self.fx
        receipt = fx.receipt()
        receipt['run_raw_after']['path'] = str(fx.previous / 'different.raw')
        write_json(fx.previous / 'receipt.json', receipt)
        with self.assertRaises(ValueError): invoke(fx, pin=fx.pin())

        fx = RestartFixture(Path(self.temp.name) / 'seed-content')
        (fx.previous / 'run.raw').write_bytes(b'altered stopped disk')
        with self.assertRaises(ValueError): invoke(fx)

        fx = RestartFixture(Path(self.temp.name) / 'producer-seed-content')
        fx.asset_paths['raw'].write_bytes(b'changed producer seed')
        current = copy.deepcopy(fx.current)
        current['raw'] = file_fact(fx.asset_paths['raw'])
        with self.assertRaises(ValueError): invoke(fx, current=current)

        fx = RestartFixture(Path(self.temp.name) / 'seed-mode')
        os.chmod(fx.previous / 'run.raw', 0o600)
        with self.assertRaises(ValueError): invoke(fx)

    def test_parent_output_must_be_exactly_twelve_regular_files(self):
        fx = self.fx
        (fx.previous / 'extra.txt').write_text('extra')
        with self.assertRaises(ValueError): invoke(fx)

        fx = RestartFixture(Path(self.temp.name) / 'missing-file')
        (fx.previous / 'qemu.log').unlink()
        with self.assertRaises(ValueError): invoke(fx)

        fx = RestartFixture(Path(self.temp.name) / 'symlink-file')
        target = fx.previous / 'gdb.log'
        target.unlink()
        target.symlink_to(fx.assets / 'raw')
        with self.assertRaises(ValueError): invoke(fx)

    def test_bound_parent_metadata_and_frozen_files_are_checked(self):
        cases = ('observer.py', 'inputs-before.json', 'inputs-after.json', 'request.json',
                 'receipt.json', 'observe.gdb', 'verify-formal-m1-system-qemu.py',
                 'events.jsonl', 'observer-config.json')
        for name in cases:
            with self.subTest(name=name):
                fx = RestartFixture(Path(self.temp.name) / ('mutate-' + name.replace('.', '-')))
                path = fx.previous / name
                path.write_bytes(path.read_bytes() + b' changed')
                with self.assertRaises(ValueError): invoke(fx)

        fx = RestartFixture(Path(self.temp.name) / 'finish-marker')
        (fx.previous / 'gdb.log').write_text('no completion marker\n')
        with self.assertRaises(ValueError): invoke(fx)

    def test_rebound_but_wrong_current_driver_or_observer_still_rejects(self):
        for name in ('verify-formal-m1-system-qemu.py', 'observer.py'):
            with self.subTest(name=name):
                fx = RestartFixture(Path(self.temp.name) / ('wrong-literal-' + name.replace('.', '-')))
                path = fx.previous / name
                path.write_bytes(path.read_bytes() + b' rebound wrong literal')
                before = json.loads((fx.previous / 'inputs-before.json').read_text())
                after = json.loads((fx.previous / 'inputs-after.json').read_text())
                key = 'verifier' if name.startswith('verify-') else 'observer'
                before['frozen_code'][key] = file_fact(path)
                after['frozen_code'][key] = file_fact(path)
                pin = fx.rewrite_inputs(before, after, update_request_hash=True)
                with self.assertRaises(ValueError): invoke(fx, pin=pin)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(add_help=False)
    parser.add_argument('--helper', type=Path, default=DEFAULT_HELPER,
                        help='path to verify-formal-m1-system-qemu.py')
    options, remaining = parser.parse_known_args()
    HELPER_PATH = options.helper.resolve(strict=True)
    HELPER = load_helper(HELPER_PATH)
    sys.argv = [sys.argv[0], *remaining]
    unittest.main()
