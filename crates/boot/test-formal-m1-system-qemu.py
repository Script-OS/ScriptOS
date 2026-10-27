#!/usr/bin/env python3
"""Synthetic unit tests for SYSTEM9/completion restart and ordinary public-wire reducers.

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
import shutil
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
            'run_raw_before': file_fact(self.previous / 'run.raw'),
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
        (self.previous / 'run.raw').write_bytes(self.asset_paths['raw'].read_bytes())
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

    def as_completion_parent(self):
        fixture = self.assets / 'namespace-fixture'
        fixture.write_bytes(b'pinned namespace fixture')
        pins = {'fixture': {'path': str(fixture), 'bytes': fixture.read_bytes(),
                            'sha256': sha_bytes(fixture.read_bytes())}}
        fixture_facts = {str(fixture): {'bytes': fixture.stat().st_size,
                                        'sha256': pins['fixture']['sha256']}}
        self.current['native_namespace_fixtures'] = fixture_facts
        self.config['scope'] = {'roles': list(self.roles),
                                'producer_root_count': len(self.roles),
                                'native_namespace_mainline': True,
                                'ordinary_completion_consume': True}
        write_json(self.previous / 'observer-config.json', self.config)
        write_json(self.previous / 'namespace-public-progress.json', {'synthetic': True})
        (self.previous / 'observer.py').write_bytes(HELPER.NAMESPACE_OBSERVER.encode())
        self.before = {**copy.deepcopy(self.current), 'frozen_code': self._frozen_facts()}
        self.after = copy.deepcopy(self.before)
        write_json(self.previous / 'inputs-before.json', self.before)
        write_json(self.previous / 'inputs-after.json', self.after)
        self.request['scope'] = 'M1 SYSTEM9 Native Namespace and durable completion consumption'
        self.request['native_namespace_fixtures'] = fixture_facts
        self.request['inputs_before_sha256'] = sha_bytes(json.dumps(self.before, sort_keys=True).encode())
        write_json(self.previous / 'request.json', self.request)
        receipt = self.receipt()
        receipt.update(self.request)
        write_json(self.previous / 'receipt.json', receipt)
        (self.previous / 'gdb.log').write_text('M1_ORDINARY_COMPLETION_CONSUME_PASS\n')
        return pins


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
        seed, parent_inputs, parent_head = invoke(self.fx)
        self.assertEqual(seed, (self.fx.previous / 'run.raw').resolve())
        self.assertEqual(len(parent_inputs), 12)
        self.assertIsNone(parent_head)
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

    def test_completion_parent_requires_matching_scope_fixtures_and_observer(self):
        pins = self.fx.as_completion_parent()
        digest = lambda data: sha_bytes(data)
        with mock.patch.object(HELPER, 'validate_ordinary_completion_consume_events') as validate:
            seed, _, parent_head = HELPER.validate_restart(self.fx.previous, self.fx.pin(),
                                              self.fx.current, pins, digest)
            self.assertEqual(seed, (self.fx.previous / 'run.raw').resolve())
            self.assertIs(parent_head, validate.return_value)
            self.assertEqual(len(list(self.fx.previous.iterdir())), 13)
            validate.assert_called_once()
            self.assertIs(validate.call_args.args[2], pins)
            self.assertIs(validate.call_args.args[3], digest)
            with self.assertRaises(ValueError):
                HELPER.validate_restart(self.fx.previous, self.fx.pin(), self.fx.current)
            changed = copy.deepcopy(self.fx.current)
            changed['native_namespace_fixtures'] = {}
            with self.assertRaises(ValueError):
                HELPER.validate_restart(self.fx.previous, self.fx.pin(), changed, pins, digest)
            progress = self.fx.previous / 'namespace-public-progress.json'
            payload = progress.read_bytes()
            progress.unlink()
            with self.assertRaises(ValueError):
                HELPER.validate_restart(self.fx.previous, self.fx.pin(), self.fx.current, pins, digest)
            progress.write_bytes(payload)
            (self.fx.previous / 'observer.py').write_bytes(HELPER.OBSERVER.encode())
            with self.assertRaises(ValueError):
                HELPER.validate_restart(self.fx.previous, self.fx.pin(), self.fx.current, pins, digest)

    def _restart_completion_parent(self, fx, ancestor_inputs):
        """Turn a copied valid completion PASS into a second-generation PASS."""
        parent = fx.root / 'restart-parent'
        shutil.copytree(fx.previous, parent, dirs_exist_ok=True)
        seed = parent / 'run.raw'
        run_before = file_fact(seed)
        before = json.loads((parent / 'inputs-before.json').read_text())
        before['frozen_code'] = {
            'verifier': file_fact(parent / 'verify-formal-m1-system-qemu.py'),
            'observer': file_fact(parent / 'observer.py'),
            'config': file_fact(parent / 'observer-config.json'),
            'gdb_commands': file_fact(parent / 'observe.gdb'),
        }
        before['restart_parent'] = ancestor_inputs
        after = copy.deepcopy(before)
        write_json(parent / 'inputs-before.json', before)
        write_json(parent / 'inputs-after.json', after)
        request = json.loads((parent / 'request.json').read_text())
        request.update(startup_image='restart', restart_from=str(fx.previous.resolve()),
                       restart_receipt_sha256=fx.pin(), run_raw_before=run_before,
                       inputs_before_sha256=sha_bytes(json.dumps(before, sort_keys=True).encode()))
        write_json(parent / 'request.json', request)
        receipt = json.loads((parent / 'receipt.json').read_text())
        receipt.update(request)
        receipt['run_raw_after'] = file_fact(seed)
        write_json(parent / 'receipt.json', receipt)
        return parent

    def _completion_chain(self):
        fx = self.fx
        pins = fx.as_completion_parent()
        digest = lambda data: sha_bytes(data)
        ancestor_head = object()
        with mock.patch.object(HELPER, 'validate_ordinary_completion_consume_events',
                               return_value=ancestor_head):
            _, ancestor_inputs, _ = HELPER.validate_restart(
                fx.previous, fx.pin(), fx.current, pins, digest)
        parent = self._restart_completion_parent(fx, ancestor_inputs)
        return fx, pins, digest, ancestor_inputs, ancestor_head, parent

    def test_completion_parent_recursively_validates_prior_pass_and_threads_prior_head(self):
        fx, pins, digest, ancestor_inputs, ancestor_head, parent = self._completion_chain()
        parent_head = object()
        with mock.patch.object(HELPER, 'validate_ordinary_completion_consume_events',
                               side_effect=[ancestor_head, parent_head]) as validate:
            seed, _, returned_head = HELPER.validate_restart(
                parent, receipt_pin(parent / 'receipt.json'), fx.current, pins, digest)
        self.assertEqual(seed, (parent / 'run.raw').resolve())
        self.assertIs(returned_head, parent_head)
        self.assertEqual(validate.call_count, 2)
        self.assertIsNone(validate.call_args_list[0].args[4])
        self.assertIs(validate.call_args_list[1].args[4], ancestor_head)
        self.assertEqual(json.loads((parent / 'inputs-before.json').read_text())['restart_parent'],
                         ancestor_inputs)

    def test_completion_restart_rejects_wrong_or_missing_grandparent_pin(self):
        for label, mutate in (
            ('wrong-pin', lambda r: r.update(restart_receipt_sha256=(
                ('0' if r['restart_receipt_sha256'][0] != '0' else '1')
                + r['restart_receipt_sha256'][1:]))),
            ('missing-pin', lambda r: r.pop('restart_receipt_sha256')),
        ):
            with self.subTest(label=label):
                fx, pins, digest, _, _, parent = self._completion_chain()
                request = json.loads((parent / 'request.json').read_text())
                mutate(request)
                write_json(parent / 'request.json', request)
                receipt = json.loads((parent / 'receipt.json').read_text())
                mutate(receipt)
                write_json(parent / 'receipt.json', receipt)
                with mock.patch.object(HELPER, 'validate_ordinary_completion_consume_events'):
                    with self.assertRaises(ValueError):
                        HELPER.validate_restart(parent, receipt_pin(parent / 'receipt.json'),
                                                fx.current, pins, digest)

    def test_completion_restart_rejects_disk_fact_drift_and_cycles(self):
        fx, pins, digest, _, _, parent = self._completion_chain()
        request = json.loads((parent / 'request.json').read_text())
        request['run_raw_before']['sha256'] = '0' * 64
        write_json(parent / 'request.json', request)
        receipt = json.loads((parent / 'receipt.json').read_text())
        receipt.update(request)
        write_json(parent / 'receipt.json', receipt)
        with mock.patch.object(HELPER, 'validate_ordinary_completion_consume_events'):
            with self.assertRaisesRegex(ValueError, 'copied from its exact seed'):
                HELPER.validate_restart(parent, receipt_pin(parent / 'receipt.json'),
                                        fx.current, pins, digest)

        fx, pins, digest, _, _, parent = self._completion_chain()
        request = json.loads((parent / 'request.json').read_text())
        request['restart_from'] = str(parent.resolve())
        write_json(parent / 'request.json', request)
        receipt = json.loads((parent / 'receipt.json').read_text())
        receipt.update(request)
        write_json(parent / 'receipt.json', receipt)
        with self.assertRaises(ValueError):
            HELPER.validate_restart(parent, receipt_pin(parent / 'receipt.json'),
                                    fx.current, pins, digest)

    def test_completion_restart_rejects_malformed_ancestry_fields(self):
        mutations = {
            'noncanonical-path': lambda r, fx: r.update(restart_from=str(fx.previous) + '/.'),
            'empty-path': lambda r, fx: r.update(restart_from=''),
            'non-string-pin': lambda r, fx: r.update(restart_receipt_sha256=7),
        }
        for label, mutate in mutations.items():
            with self.subTest(label=label):
                fx, pins, digest, _, _, parent = self._completion_chain()
                request = json.loads((parent / 'request.json').read_text())
                mutate(request, fx)
                write_json(parent / 'request.json', request)
                receipt = json.loads((parent / 'receipt.json').read_text())
                receipt.update(request)
                write_json(parent / 'receipt.json', receipt)
                with mock.patch.object(HELPER, 'validate_ordinary_completion_consume_events'):
                    with self.assertRaises(ValueError):
                        HELPER.validate_restart(parent, receipt_pin(parent / 'receipt.json'),
                                                fx.current, pins, digest)

    def test_producer_start_parent_behavior_is_preserved(self):
        seed, _, parent_head = invoke(self.fx)
        self.assertEqual(seed, (self.fx.previous / 'run.raw').resolve())
        self.assertIsNone(parent_head)

    def test_seed_change_between_validation_and_copy_rejects_before_copy(self):
        seed, parent_inputs, _ = invoke(self.fx)
        copy_path = Path(self.temp.name) / 'refused-copy.raw'
        seed.write_bytes(b'changed after validation returned')
        with self.assertRaises(ValueError):
            HELPER.copy_run_disk(seed, copy_path, parent_inputs[str(seed)])
        self.assertFalse(copy_path.exists())

    def test_pre_qemu_parent_snapshot_rejects_added_removed_or_nonregular_members(self):
        for change in ('added', 'removed', 'symlink', 'directory'):
            with self.subTest(change=change):
                fx = RestartFixture(Path(self.temp.name) / ('pre-qemu-' + change))
                _, expected, _ = invoke(fx)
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
                _, expected, _ = invoke(fx)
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



def ordinary_handle(kind, slot):
    return (kind << 48) | (1 << 24) | slot


class OrdinaryFixture:
    """Synthetic public-wire fixture, never an actual Guest PASS/receipt."""
    def __init__(self, fragmented=False, terminal_observations=(), refusal_at=None,
                 refusal_count=0, revalidate=False, interleave_reserved=None, ticks=10000, epoch=9):
        self.expected = {role: f'{role:064x}' for role in HELPER.SYSTEM_ROLES}
        self.frames = {role: 0x2000 + i*0x100 for i, role in enumerate(HELPER.SYSTEM_ROLES)}
        self.events = [{'type': 'kernel_placement', 'base': 0x100000}]
        for role in HELPER.SYSTEM_ROLES:
            f = self.frames[role]; pc = 0x8000 + role*4
            self.events.extend([
                {'type': 'ready_request', 'role': role, 'digest': self.expected[role],
                 'canonical': True, 'frame': f, 'sepc_before': pc},
                {'type': 'ready_reply', 'role': role, 'status': 0, 'canonical': True,
                 'frame': f, 'sepc_before': pc, 'sepc_after': pc+4}])
        self.sequence = 0; self.next_slot = 100; self.request_id = 0
        self.refusal_at = refusal_at; self.refusal_count = refusal_count
        self.interleave_reserved = interleave_reserved; self.validate_count = 0
        self.ticks = ticks; self.epoch = epoch
        self.la = ordinary_handle(17, 51); self.launch = 19; self.key = 73
        self.asid = (3 << 32) | 2
        self.header_words = [2,self.la,7,8,9,max(10000,ticks+1),10,11,12,13,16_384]
        # Synthetic reducer fixture carries only a public digest-shaped field. It does not
        # synthesize StartupData payload or claim that the original MM verified this digest.
        self.header = self.snapshot(11, self.pack(self.header_words) + bytes(144) + bytes(range(32)))
        self.start(1,0,264)
        self.mm(1,1,0)
        self.mm(3,1,0)
        for phase, length in zip(range(2,6), (10,11,12,13)):
            if fragmented:
                self.start(phase,0,5)
                self.start(phase,5,length-5)
            else:
                self.start(phase,0,length)
            if phase == 2 and revalidate:
                self.mm(1,1,0)
        # Each Start uses the original two-page (8 KiB) window. A 16 KiB
        # StartupData value therefore crosses the window boundary in two calls.
        self.start(8,0,8_192)
        self.start(8,8_192,8_192)
        self.start(6,0,0)
        if fragmented:
            self.start(6,1,0)
        self.start(7,0,0)
        self.mm(2,2,self.asid)
        self.mm(6,2,self.asid)
        self.mm(3,2,self.asid)
        self.mm(4,4,self.asid)
        self.mm(4,5,self.asid)
        for action, phase in terminal_observations:
            self.mm(action,phase,self.asid)
        self.close(2,ordinary_handle(21,200))
        if fragmented:
            self.close(2,ordinary_handle(21,201))
        self.mm(5,5,self.asid)
        self.close(11,self.la)
        self.events.extend([{'type':'ordinary_post_cleanup_restore'}, {'type':'ordinary_finish'}])

    @staticmethod
    def pack(words):
        return b''.join(x.to_bytes(8,'little') for x in words)

    def call(self, role, req, reply):
        self.sequence += 1
        return {'sequence':self.sequence, 'frame':self.frames[role],
                'sepc_before':0x9000+self.sequence*4, 'sepc_after':0x9004+self.sequence*4,
                'request':req, 'reply':reply}

    def snapshot(self, role, data):
        self.next_slot += 1; buffer = ordinary_handle(6,self.next_slot)
        req=[ordinary_handle(4,1),1|(2<<40),self.ticks,self.epoch,0x100000,len(data),0,0]
        return {'call':self.call(role,req,[0,buffer,len(data),0]), 'bytes_hex':data.hex()}

    def emit(self,role,req,reply,snapshot=None,header=None):
        self.events.append({'type':'ordinary_call','role':role,
                            'call':self.call(role,req,reply),
                            'snapshot':snapshot,'header_snapshot':header})

    def start(self,phase,offset,length):
        count=1 if phase in (1,7) else 2
        header=(24).to_bytes(4,'little')+(32).to_bytes(2,'little')+bytes(2)
        header+=(3).to_bytes(2,'little')+count.to_bytes(2,'little')
        header+=(32).to_bytes(4,'little')+(56).to_bytes(4,'little')
        header+=(56+count*40).to_bytes(4,'little')+bytes(8)
        first=self.pack([self.header['call']['reply'][1],1,self.ticks,0])+ self.epoch.to_bytes(4,'little')+bytes(4)
        data=header+self.pack([phase,offset,length])+first
        if count==2:
            if phase==6:
                data+=self.pack([ordinary_handle(21,300+offset),0,0,0])+bytes(4)+b'\x01'+bytes(3)
            else:
                data+=self.pack([ordinary_handle(6,400),1,self.ticks,1])+self.epoch.to_bytes(4,'little')+bytes(4)
        self.request_id += 1
        for refused in range(self.refusal_count if self.refusal_at == (phase,offset) else 0):
            snap=self.snapshot(11,data)
            req=[ordinary_handle(1,4),14|(1<<32)|(2<<40)|(count<<48),self.ticks,self.epoch,
                 self.request_id,self.launch,snap['call']['reply'][1],0]
            self.emit(11,req,[10,0,0,0],snap,self.header)
            if self.interleave_reserved == 'query': self.mm(3,1,0)
            if self.interleave_reserved == 'validate': self.mm(1,1,0)
        snap=self.snapshot(11,data)
        req=[ordinary_handle(1,4),14|(1<<32)|(2<<40)|(count<<48),self.ticks,self.epoch,
             self.request_id,self.launch,snap['call']['reply'][1],0]
        self.emit(11,req,[0,ordinary_handle(3,self.next_slot),0,0],snap,self.header)

    def mm(self,action,phase,asid):
        words=[action,0,self.key,0,0,0,0,0]
        if action == 6:
            words=[6,self.key,0x6000_0000,1,1,1,0,0]
        if action in (1,2):
            words=[action,ordinary_handle(2,500+self.validate_count if action==1 else 500),0 if action==1 else self.key,
                   self.launch,self.la,7,8,0]
            if action == 1: self.validate_count += 1
        snap=self.snapshot(2,self.pack(words))
        self.emit(2,[ordinary_handle(20,1),9,self.ticks,self.epoch,0,0,snap['call']['reply'][1],0],
                  [0,self.key,phase,asid],snap)

    def close(self,role,target):
        self.emit(role,[target,0xffffff00,0,0,0,0,0,0],[0,0,0,0])


class OrdinaryReducerTests(unittest.TestCase):
    @staticmethod
    def start_attempts(fixture):
        return [e for e in fixture.events if e.get('type') == 'ordinary_call'
                and e['role'] == 11 and e['call']['request'][0] == ordinary_handle(1,4)]

    @staticmethod
    def change_attempt_deadline(event, ticks, epoch):
        event['call']['request'][2:4] = [ticks, epoch]
        event['snapshot']['call']['request'][2:4] = [ticks, epoch]
        raw = bytearray.fromhex(event['snapshot']['bytes_hex'])
        for base in (56, 96) if len(raw) == 136 else (56,):
            if base == 96 and int.from_bytes(raw[base:base+8], 'little') >> 48 == 21:
                continue
            raw[base+16:base+24] = ticks.to_bytes(8, 'little')
            raw[base+32:base+36] = epoch.to_bytes(4, 'little')
        event['snapshot']['bytes_hex'] = raw.hex()

    def test_real_deadline_word_order_accepts_large_ticks_and_rejects_bad_epoch(self):
        self.validate(OrdinaryFixture(ticks=(1 << 32) + 10000))
        fixture = self.fixture(); self.start_attempts(fixture)[0]['call']['request'][3] = 1 << 32
        with self.assertRaises(ValueError): self.validate(fixture)
        fixture = self.fixture(); self.start_attempts(fixture)[0]['snapshot']['call']['request'][3] = 1 << 32
        with self.assertRaises(ValueError): self.validate(fixture)

    def test_exact_start_refusal_retry_keeps_full_business_gate(self):
        for phase in (1,2,3,4,5,8,6,7):
            with self.subTest(phase=phase):
                self.validate(OrdinaryFixture(refusal_at=(phase,0), refusal_count=2))
        fixture = OrdinaryFixture(refusal_at=(1,0), refusal_count=1, ticks=9000)
        self.change_attempt_deadline(self.start_attempts(fixture)[1], 9500, 9)
        self.validate(fixture)
        for observation in ('query', 'validate'):
            with self.subTest(observation=observation):
                self.validate(OrdinaryFixture(refusal_at=(2,0), refusal_count=2,
                                              interleave_reserved=observation))

    def test_start_retry_deadlines_stay_within_original_header(self):
        for ticks, epoch in ((9500,10),(10002,9)):
            with self.subTest(ticks=ticks, epoch=epoch):
                fixture = OrdinaryFixture(refusal_at=(1,0), refusal_count=1, ticks=9000)
                self.change_attempt_deadline(self.start_attempts(fixture)[1], ticks, epoch)
                with self.assertRaises(ValueError): self.validate(fixture)
        fixture = self.fixture()
        self.start_attempts(fixture)[0]['header_snapshot']['call']['request'][2] = 10002
        with self.assertRaises(ValueError): self.validate(fixture)
        fixture = self.fixture()
        mm = next(e for e in fixture.events if e.get('type') == 'ordinary_call' and e['role'] == 2)
        mm['call']['request'][2] = 10002
        with self.assertRaises(ValueError): self.validate(fixture)

    def test_start_refusal_rejects_status_residue_drift_and_missing_success(self):
        for change in ('fake invocation', 'new ID', 'launch', 'control', 'attachment handle',
                       'attachment rights', 'attachment budget', 'attachment mode',
                       'header', 'digest', 'snapshot failure', 'missing success'):
            with self.subTest(change=change):
                fixture = OrdinaryFixture(refusal_at=(2,0), refusal_count=1)
                attempts = self.start_attempts(fixture)
                refusal = next(e for e in attempts if e['call']['reply'][0] == 10)
                success = attempts[attempts.index(refusal)+1]
                if change == 'fake invocation': refusal['call']['reply'][1] = ordinary_handle(3,999)
                if change == 'new ID': success['call']['request'][4] += 1
                if change == 'launch': success['call']['request'][5] += 1
                if change == 'control': success['call']['request'][1] += 1 << 48
                if change in ('attachment handle', 'attachment rights', 'attachment budget', 'attachment mode'):
                    raw = bytearray.fromhex(success['snapshot']['bytes_hex'])
                    offset, length, value = {
                        'attachment handle': (56,8,ordinary_handle(6,999)),
                        'attachment rights': (64,8,2),
                        'attachment budget': (120,8,2),
                        'attachment mode': (132,1,1),
                    }[change]
                    raw[offset:offset+length] = value.to_bytes(length,'little')
                    success['snapshot']['bytes_hex'] = raw.hex()
                if change in ('header', 'digest'):
                    raw = bytearray.fromhex(success['header_snapshot']['bytes_hex'])
                    if change == 'header':
                        raw[16:24] = (123).to_bytes(8,'little')
                    else:
                        raw[232] ^= 1
                    success['header_snapshot'] = copy.deepcopy(success['header_snapshot'])
                    success['header_snapshot']['bytes_hex'] = raw.hex()
                if change == 'snapshot failure': refusal['snapshot']['call']['reply'][0] = 10
                if change == 'missing success': fixture.events.remove(success)
                with self.assertRaises(ValueError): self.validate(fixture)

    def test_repeated_validate_reserved_is_same_key_and_exact_selector(self):
        self.validate(OrdinaryFixture(revalidate=True))
        for change in ('key', 'wrong Reply type', 'package selector', 'launch selector'):
            with self.subTest(change=change):
                fixture = OrdinaryFixture(revalidate=True)
                validates = [e for e in fixture.events if e.get('type') == 'ordinary_call'
                             and e['role'] == 2 and e['snapshot']
                             and int.from_bytes(bytes.fromhex(e['snapshot']['bytes_hex'])[:8], 'little') == 1]
                self.assertEqual(len(validates),2)
                second = validates[1]
                if change == 'key': second['call']['reply'][1] += 1
                elif change == 'wrong Reply type':
                    raw = bytearray.fromhex(second['snapshot']['bytes_hex'])
                    raw[8:16] = ordinary_handle(3,501).to_bytes(8,'little')
                    second['snapshot']['bytes_hex'] = raw.hex()
                else:
                    raw = bytearray.fromhex(second['snapshot']['bytes_hex'])
                    offset = 40 if change == 'package selector' else 24
                    raw[offset:offset+8] = (int.from_bytes(raw[offset:offset+8], 'little')+1).to_bytes(8,'little')
                    second['snapshot']['bytes_hex'] = raw.hex()
                with self.assertRaises(ValueError): self.validate(fixture)

    def test_native19_requires_stack_success_with_exact_key_guards_and_window(self):
        for change in ('missing', 'old ABI', 'foreign key', 'multiple pages', 'zero guard', 'overflow window'):
            with self.subTest(change=change):
                fixture = OrdinaryFixture()
                if change == 'old ABI':
                    event = next(e for e in fixture.events if e.get('role') == 11 and e.get('snapshot'))
                    data = bytearray.fromhex(event['snapshot']['bytes_hex'])
                    data[:4] = (18).to_bytes(4, 'little')
                else:
                    event = next(e for e in fixture.events if e.get('role') == 2 and e.get('snapshot')
                                 and int.from_bytes(bytes.fromhex(e['snapshot']['bytes_hex'])[:8], 'little') == 6)
                    if change == 'missing':
                        fixture.events.remove(event)
                        with self.assertRaises(ValueError):
                            HELPER.validate_ordinary_events(fixture.events, fixture.expected)
                        continue
                    data = bytearray.fromhex(event['snapshot']['bytes_hex'])
                    index, value = {'foreign key': (1,fixture.key+1), 'multiple pages':(3,2),
                                    'zero guard':(4,0), 'overflow window':(2,(1<<38)-4096)}[change]
                    data[index*8:index*8+8] = value.to_bytes(8, 'little')
                event['snapshot']['bytes_hex'] = data.hex()
                with self.assertRaises(ValueError):
                    HELPER.validate_ordinary_events(fixture.events, fixture.expected)


    def fixture(self):
        return OrdinaryFixture()

    def validate(self,fixture):
        HELPER.validate_ordinary_events(fixture.events,fixture.expected)

    def test_valid_fixture_is_only_a_reducer_unit_test(self):
        self.validate(self.fixture())

    def test_multiple_contiguous_chunks_and_source_moves_are_allowed(self):
        self.validate(OrdinaryFixture(fragmented=True))

    def test_physical_closed_query_and_cancel_cannot_regress(self):
        for action in (3,4):
            for phase in (2,3,4):
                with self.subTest(action=action,phase=phase):
                    fixture=OrdinaryFixture(terminal_observations=((action,phase),))
                    with self.assertRaisesRegex(ValueError, 'PhysicalClosed observation regressed'):
                        self.validate(fixture)

    def test_repeated_physical_closed_query_and_cancel_remain_legal(self):
        self.validate(OrdinaryFixture(terminal_observations=((3,5),(4,5),(3,5),(4,5))))

    def test_query_observed_closure_seals_phase_before_cancel(self):
        fixture=self.fixture()
        query=next(e for e in fixture.events[19:-2]
                   if e['role']==2 and e['snapshot']
                   and int.from_bytes(bytes.fromhex(e['snapshot']['bytes_hex'])[:8],'little')==3
                   and e['call']['reply'][2]==2)
        query['call']['reply'][2]=5
        with self.assertRaisesRegex(ValueError, 'PhysicalClosed observation regressed'):
            self.validate(fixture)

    def test_public_request_reply_and_snapshot_corruptions_fail_closed(self):
        mutations = {
            'wrong MM frame': lambda e: e['call'].__setitem__('frame',0xdead),
            'wrong PC': lambda e: e['call'].__setitem__('sepc_after',e['call']['sepc_after']+4),
            'failed Source Close': lambda e: e['call']['reply'].__setitem__(0,1),
            'Close payload residue': lambda e: e['call']['reply'].__setitem__(2,1),
            'event residue': lambda e: e.__setitem__('refund',True),
        }
        for name, mutate in mutations.items():
            with self.subTest(name=name):
                fixture=self.fixture()
                event=next(e for e in fixture.events if e.get('type')=='ordinary_call' and e['call']['request'][0]>>48==21)
                mutate(event)
                with self.assertRaises(ValueError): self.validate(fixture)
        for name in ('wrong snapshot frame','snapshot PC','snapshot count','snapshot failure','snapshot descriptor'):
            with self.subTest(name=name):
                fixture=self.fixture(); e=fixture.events[19]
                s=e['snapshot']['call']
                if name=='wrong snapshot frame': s['frame']=0xdead
                if name=='snapshot PC': s['sepc_after']+=4
                if name=='snapshot count': s['reply'][2]-=8
                if name=='snapshot failure': s['reply'][0]=1
                if name=='snapshot descriptor': e['call']['request'][6]+=1
                with self.assertRaises(ValueError): self.validate(fixture)

    def test_old_key_fake_ack_replay_and_missing_cleanup_rejected(self):
        for name in ('old key','Query fake ACK','Begin absent AS','missing phase',
                     'missing LA','missing restore','extra finish','replayed event','early Source Close'):
            with self.subTest(name=name):
                fixture=self.fixture(); ordinary=fixture.events[19:-2]
                mm=lambda action: next(e for e in ordinary if e['role']==2 and e['snapshot'] and int.from_bytes(bytes.fromhex(e['snapshot']['bytes_hex'])[:8],'little')==action)
                if name=='old key': mm(4)['call']['reply'][1]+=1
                if name=='Query fake ACK':
                    e=mm(5); raw=bytearray.fromhex(e['snapshot']['bytes_hex']);raw[:8]=(3).to_bytes(8,'little');e['snapshot']['bytes_hex']=raw.hex()
                if name=='Begin absent AS': mm(2)['call']['reply'][3]=0
                if name=='missing phase':
                    startup = next(e for e in ordinary if e['role']==11 and e['snapshot']
                                   and int.from_bytes(bytes.fromhex(e['snapshot']['bytes_hex'])[32:40], 'little')==8)
                    fixture.events.remove(startup)
                if name=='missing LA': del fixture.events[-3]
                if name=='missing restore': del fixture.events[-2]
                if name=='extra finish': fixture.events.append({'type':'finish'})
                if name=='replayed event': fixture.events.insert(20,copy.deepcopy(fixture.events[19]))
                if name=='early Source Close':
                    e=next(e for e in ordinary if e['call']['request'][0]>>48==21);fixture.events.remove(e);fixture.events.insert(20,e)
                with self.assertRaises(ValueError): self.validate(fixture)

    def test_legacy_header_and_unknown_phase_nine_are_rejected(self):
        for legacy in ('revision 1', '232-byte header', 'startup below minimum', 'startup above maximum'):
            with self.subTest(legacy=legacy):
                fixture = self.fixture()
                header = fixture.header
                raw = bytearray.fromhex(header['bytes_hex'])
                if legacy == 'revision 1':
                    raw[:8] = (1).to_bytes(8, 'little')
                elif legacy == '232-byte header':
                    raw = raw[:232]
                    header['call']['request'][5] = 232
                    header['call']['reply'][2] = 232
                else:
                    size = 127 if legacy == 'startup below minimum' else 65_537
                    raw[80:88] = size.to_bytes(8, 'little')
                header['bytes_hex'] = raw.hex()
                with self.assertRaises(ValueError):
                    self.validate(fixture)
        fixture = self.fixture()
        startup = next(e for e in fixture.events[19:-2] if e['role']==11 and e['snapshot']
                       and int.from_bytes(bytes.fromhex(e['snapshot']['bytes_hex'])[32:40], 'little')==8)
        raw = bytearray.fromhex(startup['snapshot']['bytes_hex'])
        raw[32:40] = (9).to_bytes(8, 'little')
        startup['snapshot']['bytes_hex'] = raw.hex()
        with self.assertRaises(ValueError):
            self.validate(fixture)
        fixture = self.fixture()
        startup = next(e for e in fixture.events[19:-2] if e['role']==11 and e['snapshot']
                       and int.from_bytes(bytes.fromhex(e['snapshot']['bytes_hex'])[32:40], 'little')==8)
        raw = bytearray.fromhex(startup['snapshot']['bytes_hex'])
        raw[48:56] = (127).to_bytes(8, 'little')
        startup['snapshot']['bytes_hex'] = raw.hex()
        second = [e for e in fixture.events[19:-2] if e['role']==11 and e['snapshot']
                  and int.from_bytes(bytes.fromhex(e['snapshot']['bytes_hex'])[32:40], 'little')==8][1]
        fixture.events.remove(second)
        with self.assertRaisesRegex(ValueError, 'ordinary chunk phase is incomplete'):
            self.validate(fixture)

    def test_native19_descriptor_is_rejected_by_the_current_native24_oracle(self):
        fixture = self.fixture()
        first = self.start_attempts(fixture)[0]
        raw = bytearray.fromhex(first['snapshot']['bytes_hex'])
        raw[:4] = (19).to_bytes(4, 'little')
        first['snapshot']['bytes_hex'] = raw.hex()
        with self.assertRaisesRegex(ValueError, 'Start descriptor fixed fields differ'):
            self.validate(fixture)

    def test_startup_chunk_missing_duplicate_and_out_of_order_rejected(self):
        fixture = OrdinaryFixture(fragmented=True)
        startup_calls = [e for e in fixture.events[19:-2] if e['role']==11 and e['snapshot']
                         and int.from_bytes(bytes.fromhex(e['snapshot']['bytes_hex'])[32:40], 'little')==8]
        self.assertEqual(len(startup_calls), 2)
        fixture.events.remove(startup_calls[1])
        with self.assertRaisesRegex(ValueError, 'ordinary chunk phase is incomplete'):
            self.validate(fixture)

        fixture = OrdinaryFixture(fragmented=True)
        startup_calls = [e for e in fixture.events[19:-2] if e['role']==11 and e['snapshot']
                         and int.from_bytes(bytes.fromhex(e['snapshot']['bytes_hex'])[32:40], 'little')==8]
        raw = bytearray.fromhex(startup_calls[1]['snapshot']['bytes_hex'])
        raw[40:48] = (0).to_bytes(8, 'little')
        startup_calls[1]['snapshot']['bytes_hex'] = raw.hex()
        with self.assertRaisesRegex(ValueError, 'chunk Borrow or contiguous bounds differ'):
            self.validate(fixture)

        fixture = OrdinaryFixture()
        startup = next(e for e in fixture.events[19:-2] if e['role']==11 and e['snapshot']
                       and int.from_bytes(bytes.fromhex(e['snapshot']['bytes_hex'])[32:40], 'little')==8)
        raw = bytearray.fromhex(startup['snapshot']['bytes_hex'])
        raw[32:40] = (6).to_bytes(8, 'little')
        startup['snapshot']['bytes_hex'] = raw.hex()
        with self.assertRaisesRegex(ValueError, 'missing/replayed/out-of-order ordinary phase'):
            self.validate(fixture)

    def test_descriptor_phase_borrow_and_source_move_corruptions_rejected(self):
        for phase in (6, 8):
            for offset,length,value in ((6,2,1),(24,8,1),(64,8,2),(80,8,1),(128,4,1),
                                        (132,1,0 if phase == 6 else 1)):
                with self.subTest(phase=phase, offset=offset):
                    fixture=self.fixture()
                    e=next(e for e in fixture.events[19:-2] if e['role']==11 and e['snapshot'] and int.from_bytes(bytes.fromhex(e['snapshot']['bytes_hex'])[32:40],'little')==phase)
                    raw=bytearray.fromhex(e['snapshot']['bytes_hex']);raw[offset:offset+length]=value.to_bytes(length,'little');e['snapshot']['bytes_hex']=raw.hex()
                    with self.assertRaises(ValueError): self.validate(fixture)
    def test_legacy_gate_rejects_ordinary_trace(self):
        fixture=self.fixture()
        with self.assertRaises(ValueError): HELPER.validate_events(fixture.events,fixture.expected)

    def test_entry_reduction_accepts_delayed_start_restore_without_mutating_capture(self):
        for refusal in (False, True):
            with self.subTest(refusal=refusal):
                fixture = OrdinaryFixture(refusal_at=(2,0) if refusal else None,
                                          refusal_count=1 if refusal else 0,
                                          interleave_reserved='query' if refusal else None)
                start = fixture.events.pop(19)
                fixture.events.insert(21, start)
                original = copy.deepcopy(fixture.events)
                self.validate(fixture)
                self.assertEqual(fixture.events, original)
                self.assertEqual([e['role'] for e in fixture.events[19:22]], [2,2,11])

    def test_restore_order_rejects_same_role_reversal_and_cross_role_cycle(self):
        fixture = self.fixture()
        fixture.events[20], fixture.events[21] = fixture.events[21], fixture.events[20]
        with self.assertRaisesRegex(ValueError, 'capture causality'):
            self.validate(fixture)
        fixture = self.fixture()
        a1, b1 = copy.deepcopy(fixture.events[19:21])
        a2, b2 = copy.deepcopy(a1), copy.deepcopy(b1)
        for sequence, event in enumerate((a1,b1,a2,b2), 1):
            event['call']['sequence'] = sequence
            event['snapshot'] = event['header_snapshot'] = None
        # Both roles restore in their own entry order, but B2 cannot enter
        # after A2 and restore before A1 has even restored to permit A2.
        with self.assertRaisesRegex(ValueError, 'capture causality'):
            HELPER.ordinary_entry_order([b1,b2,a1,a2], fixture.frames)

    def test_snapshot_entry_also_advances_restore_frontier(self):
        fixture = self.fixture()
        a1, b1 = copy.deepcopy(fixture.events[19:21])
        a2 = copy.deepcopy(a1)
        a1['snapshot'] = a1['header_snapshot'] = None
        b1['snapshot'] = b1['header_snapshot'] = None
        a2['header_snapshot'] = None
        a1['call']['sequence'] = 1
        a2['snapshot']['call']['sequence'] = 2
        b1['call']['sequence'] = 3
        a2['call']['sequence'] = 4
        with self.assertRaisesRegex(ValueError, 'capture causality'):
            HELPER.ordinary_entry_order([b1,a1,a2], fixture.frames)

    def test_capture_ledger_rejects_duplicates_snapshot_collisions_and_rebinding(self):
        for change in ('consumer duplicate', 'consumer snapshot collision',
                       'snapshot collision', 'shared proof rebound',
                       'snapshot after consumer', 'snapshot owner'):
            with self.subTest(change=change):
                fixture = self.fixture()
                a, b = fixture.events[19:21]
                if change == 'consumer duplicate':
                    b['call']['sequence'] = a['call']['sequence']
                elif change == 'consumer snapshot collision':
                    b['call']['sequence'] = a['snapshot']['call']['sequence']
                elif change == 'snapshot collision':
                    b['snapshot']['call']['sequence'] = a['snapshot']['call']['sequence']
                elif change == 'shared proof rebound':
                    event = self.start_attempts(fixture)[1]
                    event['header_snapshot'] = copy.deepcopy(event['header_snapshot'])
                    event['header_snapshot']['bytes_hex'] = 'ff' + event['header_snapshot']['bytes_hex'][2:]
                elif change == 'snapshot after consumer':
                    a['snapshot']['call']['sequence'] = b['call']['sequence'] + 1000
                elif change == 'snapshot owner':
                    a['snapshot']['call']['frame'] = fixture.frames[2]
                with self.assertRaises(ValueError):
                    self.validate(fixture)

    def test_entry_sort_keeps_early_source_close_and_cleanup_restore_residue_rejected(self):
        fixture = self.fixture()
        close = next(e for e in fixture.events if e.get('type') == 'ordinary_call'
                     and e['call']['request'][0] >> 48 == 21)
        fixture.events.remove(close)
        fixture.events.insert(20, close)
        with self.assertRaises(ValueError):
            self.validate(fixture)
        fixture = self.fixture()
        # An older-entry MM return after LA cleanup must not disappear when sorted.
        mm = fixture.events.pop(-4)
        fixture.events.insert(-2, mm)
        with self.assertRaisesRegex(ValueError, 'after child LA cleanup in restore order'):
            self.validate(fixture)

    def test_source_move_unsupported_operation_remains_a_business_failure(self):
        fixture = self.fixture()
        move = next(e for e in self.start_attempts(fixture)
                    if int.from_bytes(bytes.fromhex(e['snapshot']['bytes_hex'])[32:40], 'little') == 6)
        move['call']['reply'] = [5,0,0,0]
        with self.assertRaisesRegex(ValueError, 'fresh actual Invocation success'):
            self.validate(fixture)

    def test_hardware_callback_captures_nested_mm_before_original_start_restore(self):
        import types
        fixture = self.fixture()
        start, validate, query = copy.deepcopy(fixture.events[19:22])
        memory = {}; registers = {}
        def put(address, data):
            memory.update({address+i:byte for i,byte in enumerate(data)})
        class Breakpoint:
            def __init__(self, address, **options):
                self.enabled = True
        class Command:
            def __init__(self, *args):
                pass
        gdb = types.SimpleNamespace(Breakpoint=Breakpoint, Command=Command,
            BP_HARDWARE_BREAKPOINT=8, COMMAND_USER=1, write=lambda _:None,
            parse_and_eval=lambda name:registers[name],
            selected_inferior=lambda:types.SimpleNamespace(
                read_memory=lambda address,count:bytes(memory[address+i] for i in range(count))))
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary)
            write_json(path/'observer-config.json', {'digests':fixture.expected,
                'symbols':{'boot_entry':0x100, 'storage':0x1000, 'current_context_offset':8,
                           'uaccess_copy':0x500, 'uaccess_success':0x598}})
            with mock.patch.dict(sys.modules, {'gdb':gdb}), mock.patch.dict(os.environ, {'SCRIPTOS_M1_OBSERVER_OUTPUT':temporary}):
                ns = {}; exec(HELPER.ORDINARY_OBSERVER, ns)
                try:
                    ns.update(base=0x1000, all_replies=True, role_frames=fixture.frames,
                              runtime_uaccess_checked=True)
                    def enter(role, call):
                        frame = fixture.frames[role]
                        put(0x2008, frame.to_bytes(8,'little'))
                        put(frame+80, fixture.pack(call['request']))
                        put(frame+0x100, call['sepc_before'].to_bytes(8,'little'))
                        self.assertFalse(ns['observe_capability']())
                    def restore(role, call):
                        frame = fixture.frames[role]
                        put(0x2008, frame.to_bytes(8,'little'))
                        put(frame+80, fixture.pack(call['reply']))
                        put(frame+0x100, call['sepc_after'].to_bytes(8,'little'))
                        self.assertFalse(ns['restored']())
                    def snapshot(role, proof):
                        call = proof['call']; req = call['request']; address = 0x5000
                        enter(role, call)
                        registers.update({'$a0':address, '$a1':req[4], '$a2':req[5], '$a3':0})
                        self.assertFalse(ns['observe_uaccess_entry']())
                        put(address, bytes.fromhex(proof['bytes_hex']))
                        registers.update({'$a0':address+req[5], '$a1':req[4]+req[5], '$a2':0, '$a3':0})
                        self.assertFalse(ns['observe_uaccess_success']())
                        restore(role, call)
                    snapshot(11, start['header_snapshot'])
                    snapshot(11, start['snapshot'])
                    enter(11, start['call'])
                    for event in (validate, query):
                        snapshot(2, event['snapshot'])
                        enter(2, event['call'])
                        restore(2, event['call'])
                    restore(11, start['call'])
                    captured = [json.loads(line) for line in (path/'events.jsonl').read_text().splitlines()]
                    captured = [{k:v for k,v in event.items() if k != "wall"} for event in captured]
                    self.assertEqual(captured, [validate,query,start])
                    fixture.events[19:22] = captured
                    original = copy.deepcopy(fixture.events)
                    self.validate(fixture)
                    self.assertEqual(fixture.events, original)
                finally:
                    ns['events'].close()

    def test_hardware_callback_records_original_snapshot_and_start_frame(self):
        import types
        fixture=self.fixture()
        memory={}; breakpoints=[]; output=[]; registers={}; reads=[]
        def put(address,data):
            memory.update({address+i:byte for i,byte in enumerate(data)})
        def read(address,count):
            reads.append((address,count))
            return bytes(memory[address+i] for i in range(count))
        class Breakpoint:
            def __init__(self,address,**options):
                self.enabled=True; breakpoints.append((self,address,options))
        class Command:
            def __init__(self,*args): pass
        gdb=types.SimpleNamespace(Breakpoint=Breakpoint,Command=Command,
            BP_HARDWARE_BREAKPOINT=8,COMMAND_USER=1,write=output.append,
            parse_and_eval=lambda name: registers[name],
            selected_inferior=lambda: types.SimpleNamespace(read_memory=read))
        symbols={'boot_entry':0x100,'storage':0x1000,'current_context_offset':8,
                 'mm_capability':0x300,'ordinary_capability':0x400,
                 'uaccess_copy':0x500,'uaccess_success':0x598}
        with tempfile.TemporaryDirectory() as temporary:
            root=Path(temporary)
            write_json(root/'observer-config.json',{'digests':fixture.expected,'symbols':symbols})
            with mock.patch.dict(sys.modules,{'gdb':gdb}), mock.patch.dict(os.environ,{'SCRIPTOS_M1_OBSERVER_OUTPUT':temporary}):
                namespace={}
                exec(HELPER.ORDINARY_OBSERVER,namespace)
                try:
                    namespace.update(base=0x1000,all_replies=True,role_frames=fixture.frames,
                                     runtime_uaccess_checked=True)
                    frame=fixture.frames[11]
                    put(0x2008,frame.to_bytes(8,'little'))
                    start=fixture.events[19]
                    for proof in (start['header_snapshot'],start['snapshot']):
                        call=proof['call']
                        put(frame+80,fixture.pack(call['request']))
                        put(frame+0x100,call['sepc_before'].to_bytes(8,'little'))
                        self.assertFalse(namespace['observe_capability']())
                        output_address=0x5000
                        registers.update({'$a0':output_address,'$a1':call['request'][4],
                                          '$a2':call['request'][5],'$a3':0})
                        self.assertFalse(namespace['observe_uaccess_entry']())
                        put(output_address,bytes.fromhex(proof['bytes_hex']))
                        registers.update({'$a0':output_address+call['request'][5],
                                          '$a1':call['request'][4]+call['request'][5],
                                          '$a2':0,'$a3':0})
                        self.assertFalse(namespace['observe_uaccess_success']())
                        put(frame+80,fixture.pack(call['reply']))
                        put(frame+0x100,call['sepc_after'].to_bytes(8,'little'))
                        self.assertFalse(namespace['restored']())
                    call=start['call']
                    put(frame+80,fixture.pack(call['request']))
                    put(frame+0x100,call['sepc_before'].to_bytes(8,'little'))
                    self.assertFalse(namespace['observe_capability']())
                    put(frame+80,fixture.pack(call['reply']))
                    put(frame+0x100,call['sepc_after'].to_bytes(8,'little'))
                    self.assertFalse(namespace['restored']())
                    captured=[json.loads(line) for line in (root/'events.jsonl').read_text().splitlines()]
                    captured=[{k:v for k,v in event.items() if k != "wall"} for event in captured]
                    self.assertEqual(captured,[start])
                    self.assertTrue(all(options['type']==gdb.BP_HARDWARE_BREAKPOINT for _,_,options in breakpoints))
                    self.assertFalse(any(address==0x100000 for address,_ in reads))
                finally:
                    namespace['events'].close()

    def test_observer_source_is_hardware_read_only_and_opt_in(self):
        import ast
        ast.parse(HELPER.OBSERVER); ast.parse(HELPER.ORDINARY_OBSERVER)
        self.assertIn('type=gdb.BP_HARDWARE_BREAKPOINT',HELPER.ORDINARY_OBSERVER)
        self.assertNotIn('read_memory(req[4],req[5])',HELPER.ORDINARY_OBSERVER)
        self.assertIn('observe_uaccess_success',HELPER.ORDINARY_OBSERVER)
        self.assertNotIn('write_memory',HELPER.ORDINARY_OBSERVER)
        self.assertNotIn('ordinary_call',HELPER.OBSERVER)
        self.assertNotIn(HELPER.ORDINARY_MARKER,HELPER.OBSERVER)
        self.assertIn(HELPER.ORDINARY_MARKER,HELPER.ORDINARY_OBSERVER)

    def test_namespace_mainline_is_an_independent_public_frame_scope(self):
        import ast
        ast.parse(HELPER.NAMESPACE_OBSERVER)
        self.assertIn('type=gdb.BP_HARDWARE_BREAKPOINT',HELPER.NAMESPACE_OBSERVER)
        self.assertIn('namespace_process_exit',HELPER.NAMESPACE_OBSERVER)
        self.assertIn('namespace_uaccess_done',HELPER.NAMESPACE_OBSERVER)
        self.assertIn('namespace_mainline_finish',HELPER.NAMESPACE_OBSERVER)
        self.assertNotIn(HELPER.NAMESPACE_MAINLINE_MARKER,HELPER.OBSERVER)
        self.assertNotIn(HELPER.NAMESPACE_MAINLINE_MARKER,HELPER.ORDINARY_OBSERVER)
        self.assertIn('no CallId',str(HELPER.validate_native_namespace_mainline_events.__doc__))
        fixture_pins={b'/app/program/app':{'path':'synthetic-consumer','bytes':b'consumer','sha256':sha_bytes(b'consumer')},
                      b'/deps/answer/lib/answer.so':{'path':'synthetic-provider','bytes':b'provider','sha256':sha_bytes(b'provider')}}
        with self.assertRaises(ValueError):
            HELPER.validate_native_namespace_mainline_events([], {role:f'{role:064x}' for role in HELPER.SYSTEM_ROLES},fixture_pins)

    def test_snapshot_copy_hook_rejects_mismatched_or_missing_real_copy(self):
        import types
        fixture=self.fixture(); proof=fixture.events[19]['snapshot']; call=proof['call']
        frame=fixture.frames[11]
        for fault in ('wrong pointer','wrong length','wrong direction','wrong frame',
                      'duplicate copy','missing success','wrong success PC'):
            with self.subTest(fault=fault), tempfile.TemporaryDirectory() as temporary:
                memory={}; registers={}; breakpoints=[]
                def put(address,data):
                    memory.update({address+i:byte for i,byte in enumerate(data)})
                class Breakpoint:
                    def __init__(self,address,**options):
                        self.enabled=True; breakpoints.append(self)
                class Command:
                    def __init__(self,*args): pass
                gdb=types.SimpleNamespace(Breakpoint=Breakpoint,Command=Command,
                    BP_HARDWARE_BREAKPOINT=8,COMMAND_USER=1,write=lambda _:None,
                    parse_and_eval=lambda name:registers[name],
                    selected_inferior=lambda:types.SimpleNamespace(
                        read_memory=lambda address,count:bytes(memory[address+i] for i in range(count))))
                write_json(Path(temporary)/'observer-config.json',{
                    'digests':fixture.expected,'symbols':{'boot_entry':0x100,'storage':0x1000,'current_context_offset':8,
                    'uaccess_copy':0x500,'uaccess_success':0x598}})
                with mock.patch.dict(sys.modules,{'gdb':gdb}), mock.patch.dict(os.environ,{'SCRIPTOS_M1_OBSERVER_OUTPUT':temporary}):
                    ns={}; exec(HELPER.ORDINARY_OBSERVER,ns)
                    try:
                        ns.update(base=0x1000,all_replies=True,role_frames=fixture.frames,
                                  runtime_uaccess_checked=True)
                        put(0x2008,frame.to_bytes(8,'little'))
                        put(frame+80,fixture.pack(call['request']))
                        put(frame+0x100,call['sepc_before'].to_bytes(8,'little'))
                        self.assertFalse(ns['observe_capability']())
                        registers.update({'$a0':0x5000,'$a1':call['request'][4],
                                          '$a2':call['request'][5],'$a3':0})
                        if fault=='wrong pointer': registers['$a1']+=1
                        if fault=='wrong length': registers['$a2']-=1
                        if fault=='wrong direction': registers['$a3']=1
                        if fault=='wrong frame': put(0x2008,fixture.frames[2].to_bytes(8,'little'))
                        if fault in ('wrong pointer','wrong length','wrong direction','wrong frame'):
                            with self.assertRaises(ValueError): ns['observe_uaccess_entry']()
                            continue
                        self.assertFalse(ns['observe_uaccess_entry']())
                        if fault=='duplicate copy':
                            with self.assertRaisesRegex(ValueError,'duplicate'): ns['observe_uaccess_entry']()
                            continue
                        put(frame+80,fixture.pack(call['reply']))
                        put(frame+0x100,call['sepc_after'].to_bytes(8,'little'))
                        if fault=='missing success':
                            with self.assertRaisesRegex(ValueError,'without exact successful'): ns['restored']()
                            continue
                        put(0x5000,bytes.fromhex(proof['bytes_hex']))
                        registers.update({'$a0':0x5000+call['request'][5],
                                          '$a1':call['request'][4]+call['request'][5],
                                          '$a2':0,'$a3':0})
                        self.assertFalse(ns['observe_uaccess_success']())
                        put(frame+0x100,(call['sepc_after']+4).to_bytes(8,'little'))
                        with self.assertRaisesRegex(ValueError,'PC\\+4'): ns['restored']()
                    finally:
                        ns['events'].close()

    def test_ninth_ready_reply_arms_capability_hooks_before_next_request(self):
        import types
        fixture=self.fixture(); frame=fixture.frames[11]; memory={}; breakpoints=[]
        def put(address,data):
            memory.update({address+i:byte for i,byte in enumerate(data)})
        class Breakpoint:
            def __init__(self,address,**options):
                self.address=address; self.enabled=True; breakpoints.append(self)
        class Command:
            def __init__(self,*args): pass
        gdb=types.SimpleNamespace(Breakpoint=Breakpoint,Command=Command,
            BP_HARDWARE_BREAKPOINT=8,COMMAND_USER=1,write=lambda _:None,
            selected_inferior=lambda:types.SimpleNamespace(
                read_memory=lambda address,count:bytes(memory[address+i] for i in range(count))))
        symbols={'boot_entry':0x100,'storage':0x1000,'current_context_offset':8,'mm_capability':0x300,
                 'ordinary_capability':0x400,'uaccess_copy':0x500,'uaccess_success':0x598}
        with tempfile.TemporaryDirectory() as temporary:
            write_json(Path(temporary)/'observer-config.json',{'digests':fixture.expected,'symbols':symbols})
            with mock.patch.dict(sys.modules,{'gdb':gdb}), mock.patch.dict(os.environ,{'SCRIPTOS_M1_OBSERVER_OUTPUT':temporary}):
                ns={};exec(HELPER.ORDINARY_OBSERVER,ns)
                try:
                    ns.update(base=0x1000,pending=(11,frame,0x2000),
                              seen=set(fixture.expected)-{11},role_frames=fixture.frames)
                    put(0x2008,frame.to_bytes(8,'little'))
                    put(frame+0x100,(0x2004).to_bytes(8,'little'))
                    put(frame+80,fixture.pack([0,0,0,0]))
                    self.assertFalse(ns['capability_bps'])
                    self.assertFalse(ns['restored']())
                    self.assertTrue(ns['all_replies'])
                    self.assertEqual([bp.address for bp in ns['capability_bps']],['*0x1300','*0x1400'])
                    self.assertTrue(all(bp.enabled for bp in ns['capability_bps']))
                    request=fixture.events[19]['snapshot']['call']['request']
                    proof=bytes.fromhex('73100014b702040073b00210130500006f00c002')
                    put(0x1000+symbols['uaccess_success']-12,proof)
                    put(frame+80,fixture.pack(request))
                    self.assertFalse(ns['observe_capability']())
                    self.assertTrue(ns['runtime_uaccess_checked'])
                    self.assertEqual(ns['snapshot_frame'],frame)
                    ns['runtime_uaccess_checked']=False
                    put(0x1000+symbols['uaccess_success']-12,b'\x00')
                    with self.assertRaisesRegex(ValueError,'runtime uaccess success opcode'):
                        ns['observe_capability']()
                finally:
                    ns['events'].close()

    def test_uaccess_success_hook_requires_exact_delivered_elf_opcodes(self):
        import struct
        copy,load,fault,end=0x3fea0,0x3fee0,0x3ff40,0x3ff88
        rows=[('__scriptos_uaccess_copy',copy),('__scriptos_uaccess_load_byte',load),
              ('__scriptos_uaccess_fault_resume',fault),('_uaccess_fault_trap',end)]
        image=bytearray(0x2000)
        image[:6]=b'\x7fELF\x02\x01'
        struct.pack_into('<Q',image,32,64)
        struct.pack_into('<HH',image,54,56,1)
        struct.pack_into('<IIQQQQQQ',image,64,1,5,0x1000,0x3f000,0,0x1000,0x1000,0x1000)
        for address,raw in ((copy,'130101fe'),(load,'03c305007310001423006500'),
                            (fault-20,'73100014b702040073b00210130500006f00c002'),
                            (end-4,'67800000')):
            data=bytes.fromhex(raw);offset=0x1000+address-0x3f000
            image[offset:offset+len(data)]=data
        with tempfile.TemporaryDirectory() as temporary:
            path=Path(temporary)/'kernel.elf'
            path.write_bytes(image)
            self.assertEqual(HELPER.ordinary_uaccess_success(path,rows),(copy,fault-8))
            offset=0x1000+fault-8-0x3f000
            image[offset]^=1
            path.write_bytes(image)
            with self.assertRaisesRegex(ValueError,'success opcode'):
                HELPER.ordinary_uaccess_success(path,rows)


class OrdinaryAcknowledgedTerminalQueryTests(unittest.TestCase):
    def after_ack(self):
        fixture = OrdinaryFixture(fragmented=True)
        # Remove only LA Close and the finish markers. Keep the real synthetic ACK,
        # then allocate new calls/snapshots through the original monotonic generator.
        # Its sequence remains above the removed LA call, avoiding any reused identity.
        fixture.events = fixture.events[:-3]
        ack = fixture.events[-1]
        self.assertEqual(int.from_bytes(bytes.fromhex(ack['snapshot']['bytes_hex'])[:8], 'little'), 5)
        self.assertEqual(ack['call']['reply'], [0, fixture.key, 5, fixture.asid])
        return fixture

    def finish(self, fixture):
        fixture.close(11, fixture.la)
        fixture.events.extend([{'type': 'ordinary_post_cleanup_restore'},
                               {'type': 'ordinary_finish'}])

    def validate(self, fixture):
        HELPER.validate_ordinary_events(fixture.events, fixture.expected)

    def test_exact_physical_closed_query_after_ack_before_la_is_legal(self):
        for count in (1, 2):
            with self.subTest(queries=count):
                fixture = self.after_ack()
                for _ in range(count):
                    fixture.mm(3, 5, fixture.asid)
                self.finish(fixture)
                original = copy.deepcopy(fixture.events)
                self.validate(fixture)
                self.assertEqual(fixture.events, original)

    def test_after_ack_query_rejects_phase_key_and_address_space_drift(self):
        for change in ('Building', 'Unbound', 'AwaitingScrub', 'NoCreator',
                       'reply key', 'request key', 'address space'):
            with self.subTest(change=change):
                fixture = self.after_ack()
                phase = {'Building': 2, 'Unbound': 3, 'AwaitingScrub': 4,
                         'NoCreator': 6}.get(change, 5)
                fixture.mm(3, phase, fixture.asid)
                query = fixture.events[-1]
                if change == 'reply key':
                    query['call']['reply'][1] += 1
                elif change == 'request key':
                    raw = bytearray.fromhex(query['snapshot']['bytes_hex'])
                    raw[16:24] = (fixture.key + 1).to_bytes(8, 'little')
                    query['snapshot']['bytes_hex'] = raw.hex()
                elif change == 'address space':
                    query['call']['reply'][3] += 1
                self.finish(fixture)
                reason = ('MM creator key changed' if 'key' in change else
                          'terminal observation lacks original Building AS' if change == 'address space' else
                          'PhysicalClosed observation regressed')
                with self.assertRaisesRegex(ValueError, reason):
                    self.validate(fixture)

    def test_after_ack_terminal_query_does_not_allow_duplicate_ack_or_source_close(self):
        for repeated in ('ACK', 'Source Close'):
            with self.subTest(repeated=repeated):
                fixture = self.after_ack()
                fixture.mm(3, 5, fixture.asid)
                if repeated == 'ACK':
                    fixture.mm(5, 5, fixture.asid)
                    reason = 'ACK lacks PhysicalClosed and actual Source Close'
                else:
                    source = next(event['call']['request'][0] for event in fixture.events
                                  if event.get('type') == 'ordinary_call'
                                  and event['call']['request'][0] >> 48 == 21)
                    fixture.close(2, source)
                    reason = 'early/replayed/foreign Source Close'
                self.finish(fixture)
                with self.assertRaisesRegex(ValueError, reason):
                    self.validate(fixture)

    def test_terminal_query_cannot_replace_the_real_ack(self):
        fixture = self.after_ack()
        fixture.events.pop()  # Omit ACK, preserving the actual physical terminal and Source closes.
        fixture.mm(3, 5, fixture.asid)
        self.finish(fixture)
        with self.assertRaisesRegex(ValueError, 'child LA cleanup is absent, early or foreign'):
            self.validate(fixture)

    def test_acknowledged_terminal_query_after_la_cleanup_is_rejected(self):
        fixture = self.after_ack()
        fixture.close(11, fixture.la)
        fixture.mm(3, 5, fixture.asid)
        fixture.events.extend([{'type': 'ordinary_post_cleanup_restore'},
                               {'type': 'ordinary_finish'}])
        with self.assertRaisesRegex(ValueError, 'after child LA cleanup in restore order'):
            self.validate(fixture)


def namespace_fixture(commit_after_client_take=False, wait_before_snapshot=None):
    roles=tuple(HELPER.SYSTEM_ROLES); roots={role:f'{role:064x}' for role in roles}
    events=[{'type':'kernel_placement','base':0x100000}]; ready_frames={}
    for index,role in enumerate(roles):
        frame=0x2000+index*0x100; pc=0x8000+index*4; ready_frames[role]=frame
        events.extend([{'type':'ready_request','role':role,'digest':roots[role],'canonical':True,'frame':frame,'sepc_before':pc},
            {'type':'ready_reply','role':role,'status':0,'canonical':True,'frame':frame,'sepc_before':pc,'sepc_after':pc+4}])
    events.append({'type':'post_nine_restore'})
    sequence=0
    def raw(kind,slot): return (kind<<48)|(1<<24)|slot
    def ctl(op,mode=0,inline=0,attachments=0): return op|(mode<<32)|(inline<<40)|(attachments<<48)
    def cap(frame,req,reply,user=None,result=None):
        nonlocal sequence
        sequence+=1; pc=0x10000+sequence*4
        events.append({'type':'namespace_public_call','sequence':sequence,'frame':frame,'sepc_before':pc,'sepc_after':pc+4,
            'request':req,'reply':reply,'user_bytes_hex':None if user is None else user.hex(),
            'result_bytes_hex':None if result is None else result.hex()})
    def wait(frame,inv,ticks,epoch):
        nonlocal sequence
        sequence+=1; pc=0x10000+sequence*4
        events.append({'type':'namespace_wait','sequence':sequence,'frame':frame,'sepc_before':pc,'sepc_after':pc+4,
            'request':[4,ticks,epoch,inv,1,0,0,1],'reply':[0,0,1,1<<32]})
    def put16(b,at,x): b[at:at+2]=x.to_bytes(2,'little')
    def put32(b,at,x): b[at:at+4]=x.to_bytes(4,'little')
    def put64(b,at,x): b[at:at+8]=x.to_bytes(8,'little')
    def object_id(b,at,kind,slot,generation):
        put16(b,at,kind); put16(b,at+2,0); put32(b,at+4,slot); put32(b,at+8,generation)
    def exit_id(b,at): object_id(b,at,4,0,7); put64(b,at+12,55)
    completion=bytearray(1280); completion[:8]=b'SOSCOMP1'; put32(completion,8,1); put32(completion,12,1280)
    for at in (16,36,664,696,828): exit_id(completion,at)
    put32(completion,56,1); put32(completion,60,1); put64(completion,64,1); put64(completion,72,3)
    put32(completion,80,1); put32(completion,84,4); put32(completion,88,9)
    put32(completion,92,1); put32(completion,96,2); put64(completion,100,12); put64(completion,108,1)
    put64(completion,116,5); put32(completion,124,1); put64(completion,128,12); object_id(completion,136,4,0,7)
    put32(completion,148,0); put32(completion,684,1); put64(completion,688,2)
    completion[716:748]=b'P'*32; completion[748:780]=b'Q'*32; put32(completion,780,2)
    put32(completion,784,1); put32(completion,788,1); put32(completion,792,10); completion[796:828]=b'A'*32
    put64(completion,848,3); put32(completion,856,4); put32(completion,860,9); put32(completion,864,9)
    put16(completion,868,1); put16(completion,870,1); put32(completion,872,1); put64(completion,876,0x1000); put64(completion,884,1)
    for at,byte in ((892,b'B'),(924,b'C'),(956,b'D'),(988,b'E'),(1020,b'F'),(1052,b'G'),(1120,b'H'),(1188,b'I')):
        completion[at:at+32]=byte*32
    for at,value in ((1084,4),(1088,4),(1092,4),(1096,0),(1100,0),(1104,0),(1108,2),(1112,1),(1116,0),(1152,0),(1220,0),(1244,0)):
        put32(completion,at,value)
    app=b'/app/program/app'; dep=b'/deps/answer/lib/answer.so'
    app_elf=b'\x7fELF\x02\x01'+b'A'*200; dep_elf=b'\x7fELF\x02\x01'+b'B'*200
    pins={app:{'path':'producer/consumer.elf','bytes':app_elf,'sha256':sha_bytes(app_elf)},
          dep:{'path':'producer/provider1.elf','bytes':dep_elf,'sha256':sha_bytes(dep_elf)}}
    child=0x7000; provider=ready_frames[11]; pm=ready_frames[1]; ns=raw(13,0x101); endpoint=raw(1,7)
    for index,path in enumerate((app,dep)):
        cap(child,[ns,2,0,0,0,0,0,0],[0,123,7,0])
        path_va=0x800000+index*0x100; desc_va=0x810000+index*0x100
        path_buf=raw(6,0x200+index); desc_buf=raw(6,0x300+index); inv=raw(3,0x400+index)
        provider_path=raw(6,0x600+index); provider_ns=raw(13,0x700+index); reply=raw(2,0x800+index)
        result_buf=raw(6,0x900+index)
        cap(child,[raw(4,0x100),ctl(1,0,2),0,0,path_va,len(path),0,0],[0,path_buf,len(path),0],path)
        desc=bytearray(120); put32(desc,0,25); put16(desc,4,32); put16(desc,8,1); put16(desc,10,2)
        put32(desc,12,32); put32(desc,16,40); put32(desc,20,120); put64(desc,32,len(path))
        put64(desc,40,path_buf); put64(desc,48,1); put64(desc,56,123); put64(desc,64,0); put32(desc,72,7)
        put64(desc,80,ns); put64(desc,88,0); put64(desc,96,123); put64(desc,104,0); put32(desc,112,7)
        cap(child,[raw(4,0x100),ctl(1,0,2),0,0,desc_va,120,0,0],[0,desc_buf,120,0],bytes(desc))
        cap(child,[ns,ctl(1,1,2,2),123,7,0,64,desc_buf,0],[0,inv,0,0])
        env=bytearray(232); put32(env,0,3); put16(env,4,192); put32(env,8,232); put32(env,12,1); put32(env,16,1)
        env[6:8]=b'\x01\x00'; env[20:23]=bytes((2,1,2)); put32(env,28,7); put64(env,32,123)
        put32(env,40,index); put32(env,44,20+index); put32(env,48,1); put64(env,56,12)
        put64(env,192,0); put64(env,200,64); put64(env,208,len(path)); put64(env,216,provider_path); put64(env,224,provider_ns)
        origin=bytearray(56); put32(origin,0,0); put32(origin,4,7); origin[8]=2
        put32(origin,12,1); put64(origin,16,1); put64(origin,24,12)
        put64(origin,32,5); put64(origin,40,12); put64(origin,48,1)
        env[80:136]=origin; env[136:192]=origin
        cap(provider,[endpoint,ctl(0,3,2),123,7,0x900000,4096,0,0],[0,reply,232,0],result=bytes(env))
        cap(provider,[provider_ns,ctl(3,0,2),0,0,index,20+index,0,0],[0,1,1,12])
        cap(provider,[provider_path,ctl(2,0,2),0,0,0x930000+index*0x100,len(path),0,0],[0,len(path),0,0],result=path)
        content=app_elf if index==0 else dep_elf
        body_buffer=raw(6,0xb00+index); response_descriptor=raw(6,0xc00+index)
        if wait_before_snapshot=="body":
            wait(child,inv,123,7)
        cap(provider,[raw(4,0x500+index),ctl(1,0,2),0,0,0x910000+index*0x100,64,0,0],
            [0,body_buffer,64,0],content[:64])
        if wait_before_snapshot=="descriptor":
            wait(child,inv,123,7)
        response=bytearray(72); put32(response,0,25); put16(response,4,32); put16(response,10,1)
        put32(response,16,32); put32(response,20,72); put64(response,32,body_buffer)
        put64(response,40,1); put64(response,48,123); put32(response,64,7); response[68]=1
        cap(provider,[raw(4,0x600+index),ctl(1,0,2),0,0,0x920000+index*0x100,72,0,0],
            [0,response_descriptor,72,0],bytes(response))
        if not commit_after_client_take:
            cap(provider,[reply,ctl(1,0,2,1),0,0,64,0,response_descriptor,0],[0,0,0,0])
            cap(provider,[response_descriptor,ctl(0xffffff00),0,0,0,0,0,0],[0,0,0,0])
        if wait_before_snapshot is None:
            wait(child,inv,123,7)
        result=bytearray(56); put32(result,0,1); put16(result,4,48); put32(result,8,56); put64(result,32,64)
        result[24:26]=b"\x01\x01"
        put64(result,48,result_buf)
        cap(child,[inv,ctl(2,3,2),0,0,0xa00000+index*0x100,56,0,0],[0,56,0,0],result=bytes(result))
        if commit_after_client_take:
            cap(provider,[reply,ctl(1,0,2,1),0,0,64,0,response_descriptor,0],[0,0,0,0])
            cap(provider,[response_descriptor,ctl(0xffffff00),0,0,0,0,0,0],[0,0,0,0])
        content=app_elf if index==0 else dep_elf
        cap(child,[result_buf,ctl(2,0,2),0,0,0x940000+index*0x100,64,0,0],[0,64,0,0],result=content[:64])
        for handle in (path_buf,desc_buf,result_buf): cap(child,[handle,ctl(0xffffff00),0,0,0,0,0,0],[0,0,0,0])
        cap(child,[inv,ctl(0xffffff00),0,0,0,0,0,0],[0,0,0,0])
    cap(child,[ns,ctl(0xffffff00),0,0,0,0,0,0],[0,0,0,0])
    events.append({'type':'namespace_exit','frame':child,'sepc':0x50000,'status':1,'requested_reason':0})
    cap(pm,[raw(4,0x101),ctl(5,0,2),0,0,55,0xb00000,0,0],[0,1280,0,0],result=bytes(completion))
    cap(pm,[raw(4,0x101),ctl(6,0,1),0,0,55,0,0,0],[0,0,0,0])
    events.extend([{'type':'namespace_post_ack_restore','frame':pm,'sepc':0x60000},
                   {'type':'namespace_mainline_complete'},{'type':'namespace_mainline_finish'}])
    return events,pins,roots


class NamespaceMainlineReducerTests(unittest.TestCase):
    def test_synthetic_public_trace_accepts_offset_zero_status_one_and_full_d90(self):
        events,pins,roots=namespace_fixture()
        HELPER.validate_native_namespace_mainline_events(events,roots,pins)
        events,pins,roots=namespace_fixture(commit_after_client_take=True)
        HELPER.validate_native_namespace_mainline_events(events,roots,pins)

    def test_synthetic_public_trace_rejects_missing_wait_bad_prefix_and_bad_completion_identity(self):
        for fault in ('missing WaitControl','wrong Ready prefix','wrong completion identity','missing post-ACK restore',
                      'unexpected IPC closure','nonzero absent IPC identity','old envelope revision 1',
                      'old envelope revision 2',
                      'Wait before body snapshot','Wait before descriptor snapshot'):
            with self.subTest(fault=fault):
                events,pins,roots=namespace_fixture(wait_before_snapshot=(
                    'body' if fault=='Wait before body snapshot' else
                    'descriptor' if fault=='Wait before descriptor snapshot' else None))
                if fault=='missing WaitControl': events.pop(next(i for i,e in enumerate(events) if e.get('type')=='namespace_wait'))
                elif fault=='wrong Ready prefix': events[2]['status']=1
                elif fault=='missing post-ACK restore': events.pop(next(i for i,e in enumerate(events) if e.get('type')=='namespace_post_ack_restore'))
                elif fault in ('old envelope revision 1','old envelope revision 2'):
                    event=next(e for e in events if e.get('type')=='namespace_public_call'
                               and e['request'][0]>>48==1 and e['request'][0]&0xffffff==7
                               and e['result_bytes_hex'] is not None)
                    revision=1 if fault=='old envelope revision 1' else 2
                    data=bytearray.fromhex(event['result_bytes_hex']); data[0:4]=revision.to_bytes(4,'little')
                    event['result_bytes_hex']=bytes(data).hex()
                elif fault in ('unexpected IPC closure','nonzero absent IPC identity'):
                    event=next(e for e in events if e.get('type')=='namespace_public_call'
                               and e['request'][0]>>48==4 and e['request'][1]&0xffffffff==5)
                    data=bytearray.fromhex(event['result_bytes_hex'])
                    if fault=='unexpected IPC closure':
                        data[1220:1224]=(1).to_bytes(4,'little')
                        data[1224:1226]=(4).to_bytes(2,'little')
                        data[1228:1232]=(0).to_bytes(4,'little')
                        data[1232:1236]=(7).to_bytes(4,'little')
                        data[1236:1244]=(55).to_bytes(8,'little')
                    else:
                        data[1224]=1
                    event['result_bytes_hex']=bytes(data).hex()
                elif fault in ('Wait before body snapshot','Wait before descriptor snapshot'):
                    pass
                else:
                    event=next(e for e in events if e.get('type')=='namespace_public_call' and e['request'][1]&0xffffffff==5)
                    data=bytearray.fromhex(event['result_bytes_hex']); data[140]^=1; event['result_bytes_hex']=bytes(data).hex()
                if fault in ('Wait before body snapshot','Wait before descriptor snapshot'):
                    with self.assertRaisesRegex(ValueError,'provider response snapshot'):
                        HELPER.validate_native_namespace_mainline_events(events,roots,pins)
                else:
                    with self.assertRaises(ValueError): HELPER.validate_native_namespace_mainline_events(events,roots,pins)

    def test_synthetic_public_trace_rejects_nonnormal_status_and_extra_namespace_start(self):
        for fault in ('status','extra Start'):
            with self.subTest(fault=fault):
                events,pins,roots=namespace_fixture()
                if fault=='status': next(e for e in events if e.get('type')=='namespace_exit')['status']=0
                else:
                    start=next(e for e in events if e.get('type')=='namespace_public_call' and e['request'][0]>>48==13 and e['request'][1]&0xffffffff==1)
                    extra=copy.deepcopy(start); extra['sequence']=max(e.get('sequence',0) for e in events)+1; events.insert(-3,extra)
                with self.assertRaises(ValueError): HELPER.validate_native_namespace_mainline_events(events,roots,pins)


def completion_trace_fixture(fault=None, previous_head=None):
    namespace_events,pins,roots=namespace_fixture()
    events=[event for event in namespace_events if event.get('type')!='namespace_mainline_finish']
    role_frames={event['role']:event['frame'] for event in namespace_events if event.get('type')=='ready_request'}
    asm,pm=role_frames[11],role_frames[1]; seq=0; next_handle=0x100
    original=next(event for event in namespace_events if event.get('type')=='namespace_public_call'
        and event.get('frame')==pm and event.get('request',[0])[0]>>48==4
        and event.get('request',[0])[1]&0xffffffff==5)
    body=bytes.fromhex(original['result_bytes_hex']); sequence=41; outcome=0
    fake_b3=lambda data: sha_bytes(b'fixture-b3'+data)
    boot_generation=7; store_id=bytes([0x69])*32
    def p16(b,o,v): b[o:o+2]=v.to_bytes(2,'little')
    def p32(b,o,v): b[o:o+4]=v.to_bytes(4,'little')
    def p64(b,o,v): b[o:o+8]=v.to_bytes(8,'little')
    history=bytearray(1392); history[0:8]=b'SOSCMPH1'; p32(history,8,1); p32(history,12,112)
    history[16:48]=store_id
    if previous_head is not None:
        history[48:80]=bytes.fromhex(previous_head[0]); p64(history,80,previous_head[1])
    p64(history,88,boot_generation); p64(history,96,sequence); p64(history,104,outcome); history[112:]=body
    object_id=bytes.fromhex(fake_b3(b'ScriptOS RawStore Object v1\0'+bytes(history)))
    if fault=='history hash mismatch': object_id=bytes([object_id[0]^1])+object_id[1:]
    head_key=bytes.fromhex('2142a24c2be9e9e8bb83587a6512cd270f8527d3d1e9c6be572b027d6f019f25')
    retention_key=bytes.fromhex(fake_b3(b'ScriptOS Completion History Retention v1\0'+object_id))
    def raw(kind,slot): return (kind<<48)|(1<<24)|slot
    def ctl(op,mode=0,inline=0,attachments=0): return op|(mode<<32)|(inline<<40)|(attachments<<48)
    def call(frame,request,reply,user=None,result=None):
        nonlocal seq
        seq+=1; pc=0x80000+seq*4
        event={'type':'completion_public_call','sequence':seq,'frame':frame,'sepc_before':pc,'sepc_after':pc+4,
            'request':request,'reply':reply,'user_bytes_hex':None if user is None else user.hex(),
            'result_bytes_hex':None if result is None else result.hex()}
        events.append(event); return event
    def wait(inv):
        nonlocal seq
        seq+=1; pc=0x90000+seq*4
        events.append({'type':'completion_wait','sequence':seq,'frame':asm,'sepc_before':pc,'sepc_after':pc+4,
            'request':[4,100,1,inv,1,0,0,1],'reply':[0,0,1,1<<32]})
    def cap(kind,slot,op,inline=(0,0),descriptor=0,mode=1,inline_count=2,attachments=0):
        nonlocal next_handle
        inv=raw(3,next_handle); next_handle+=1
        event=call(asm,[raw(kind,slot),ctl(op,mode,inline_count,attachments),9001,9,inline[0],inline[1],descriptor,0],[0,inv,0,0])
        return inv,event
    def snapshot(frame,payload):
        nonlocal next_handle
        handle=raw(6,next_handle); next_handle+=1
        call(frame,[raw(4,5),ctl(1,1),9001,9,0x500000+next_handle*0x100,len(payload),0,0],[0,handle,len(payload),0],user=payload)
        return handle
    def envelope(inline=(0,0),attachment=None,provider_status=0):
        size=56 if attachment else 48; data=bytearray(size); p32(data,0,1); p16(data,4,48); p32(data,8,size); p32(data,16,provider_status)
        p64(data,32,inline[0]); p64(data,40,inline[1])
        if attachment: data[24:26]=bytes((1,1)); p64(data,48,attachment)
        return bytes(data)
    def start_pm(op,inline,descriptor=0):
        inv,event=cap(1,6,op,inline,descriptor); return inv,event
    def take(inv,payload,buffer=None):
        wait(inv); va=0x600000+seq*0x100
        call(asm,[inv,ctl(2,3,2),0,0,va,len(payload),0,0],[0,len(payload),0,0],result=payload)
        if buffer:
            handle,chunk=buffer
            call(asm,[handle,ctl(2,0,2),0,0,va+0x100,len(chunk),0,0],[0,len(chunk),0,0],result=chunk)
            call(asm,[handle,ctl(0xffffff00),0,0,0,0,0,0],[0,0,0,0])
        call(asm,[inv,ctl(0xffffff00),0,0,0,0,0,0],[0,0,0,0])
    def pm_envelope(op,inline,descriptor_words=(),deadline=(9001,9)):
        size=208+len(descriptor_words)*8; data=bytearray(size); p32(data,0,3); p16(data,4,192); p32(data,8,size); p32(data,12,1); p32(data,16,op)
        p16(data,6,1); p32(data,28,deadline[1]); p64(data,32,deadline[0])
        data[20]=2; data[21]=len(descriptor_words); p64(data,192,inline[0]); p64(data,200,inline[1])
        ident=bytearray(56); p32(ident,0,1); p32(ident,4,2); ident[8:10]=bytes((1,1)); p32(ident,12,3)
        p64(ident,16,boot_generation); p64(ident,24,12 if fault=='origin mismatch' else 11); p64(ident,32,9); p64(ident,40,10); p64(ident,48,boot_generation)
        data[80:136]=ident; data[136:192]=ident
        for i,w in enumerate(descriptor_words): p64(data,208+i*8,w)
        return bytes(data)
    def pm_receive(op,inline,words=(),deadline=(9001,9)):
        reply=raw(2,0x800+seq); data=pm_envelope(op,inline,words,deadline)
        call(pm,[raw(1,10),ctl(0,3,2),0,1,0x700000+seq*0x100,4096,0,0],[0,reply,len(data),0],result=data)
        return reply
    def pm_reply(reply,inline,descriptor=0,attachment=0,status=0):
        return call(pm,[reply,ctl(1,0,2,attachment),status,0,inline[0],inline[1],descriptor,0],[0,0,0,0])
    def result_envelope(inline=(0,0),attachment=None,provider_status=0):
        data=bytearray(56 if attachment else 48); p32(data,0,1); p16(data,4,48); p32(data,8,len(data)); p32(data,16,provider_status)
        data[24]=1 if attachment else 0; data[25]=1 if attachment else 0; p64(data,32,inline[0]); p64(data,40,inline[1])
        if attachment: p64(data,48,attachment)
        return bytes(data)
    if fault in ('prefix empty','prefix wouldblock'):
        prefix,_=start_pm(2,(0,0)); prefix_reply=pm_receive(2,(0,0))
        status=10 if fault=='prefix wouldblock' else 0
        pm_reply(prefix_reply,(0,0),status=status)
        take(prefix,result_envelope(provider_status=status))
    for index,(offset,size) in enumerate(((0,480),(480,480),(960,320))):
        request=(0,0) if index==0 else (sequence,offset)
        inv,start_event=start_pm(2,request); reply=pm_receive(2,request)
        body_handle=snapshot(pm,body[offset:offset+size])
        move=bytearray(72); p32(move,0,25); p16(move,4,32); p16(move,10,1); p32(move,16,32); p32(move,20,72)
        p64(move,32,body_handle); p64(move,40,1)
        p64(move,48,9002 if fault=='move bad grant' else start_event['request'][2])
        p64(move,56,1 if fault=='move bad budget' else 0)
        p32(move,64,start_event['request'][3]); move[68]=1
        descriptor_handle=snapshot(pm,bytes(move)); pm_reply(reply,(sequence,outcome),descriptor_handle,1)
        call(pm,[descriptor_handle,ctl(0xffffff00),0,0,0,0,0,0],[0,0,0,0])
        result_buffer=raw(6,0x300+offset//480); take(inv,result_envelope((sequence,outcome),result_buffer),(result_buffer,body[offset:offset+size]))
    def desc(words,attachment=None):
        data=bytearray(32+8*len(words)+(40 if attachment else 0)); p32(data,0,25); p16(data,4,32); p16(data,8,len(words)); p16(data,10,1 if attachment else 0); p32(data,12,32); p32(data,16,32+8*len(words) if attachment else 0); p32(data,20,len(data))
        for i,w in enumerate(words): p64(data,32+8*i,w)
        if (fault=='CAS bad attachment offset' and len(words)==13
                or fault=='begin bad attachment offset' and len(words)==4):
            p32(data,16,32+8*len(words))
        if attachment:
            handle,ticks,epoch=attachment; p64(data,32+8*len(words),handle); p64(data,40+8*len(words),3); p64(data,48+8*len(words),ticks); p64(data,56+8*len(words),1); p32(data,64+8*len(words),epoch); data[68+8*len(words)]=0
        return bytes(data)
    def raw_result(inline): return result_envelope(inline)
    def raw_op(op,words=None,inline=(0,0),attachments=0,descriptor_payload=None,result_inline=(0,0),fault_failed=False):
        descriptor=snapshot(asm,descriptor_payload if descriptor_payload is not None else desc(words)) if descriptor_payload is not None or words is not None else 0
        inv,event=cap(1,3,op,inline,descriptor,inline_count=2 if op in (5,6) else 1,attachments=attachments)
        if descriptor: call(asm,[descriptor,ctl(0xffffff00),0,0,0,0,0,0],[0,0,0,0])
        payload=result_envelope(result_inline)
        if fault_failed and op==9:
            mutable=bytearray(payload); p32(mutable,16,1); payload=bytes(mutable)
        take(inv,payload)
        if op==5 and fault in ('raw close failed','missing raw close'):
            close=events[-1]
            if fault=='missing raw close': events.pop()
            else: close['reply']=[1,0,0,0]
        return event
    obj_words=[int.from_bytes(object_id[i:i+8],'little') for i in range(0,32,8)]
    raw_op(5,obj_words,inline=(11,1392),result_inline=(0,1392))
    owner_buffer=raw(6,0x411)
    write_desc=desc([1392,0],(owner_buffer,9001,9))
    raw_op(6,[1392,0],inline=(11,0),attachments=1,descriptor_payload=write_desc,result_inline=(1392,1392))
    raw_op(7,inline=(11,0),result_inline=(11,0))
    def words_for(key):
        prior=bytes.fromhex(previous_head[0]) if key==head_key and previous_head is not None else bytes(32)
        prior_sequence=previous_head[1] if key==head_key and previous_head is not None else 0
        return [int.from_bytes(key[i:i+8],'little') for i in range(0,32,8)]+[int.from_bytes(prior[i:i+8],'little') for i in range(0,32,8)]+[prior_sequence]+obj_words
    raw_op(9,words_for(retention_key),inline=(12,0),result_inline=(12,12))
    raw_op(9,words_for(head_key),inline=(13,0),result_inline=(13,12) if fault=='CAS ref sequence mismatch' else (13,13),fault_failed=fault=='head CAS failed')
    body_digest=bytes.fromhex(fake_b3(body)); d=bytearray(64); p32(d,0,25); p16(d,4,32); p16(d,8,4); p32(d,12,32); p32(d,20,64); d[32:64]=body_digest
    if fault=='wrong digest': d[32]^=1
    confirm_descriptor=snapshot(asm,bytes(d)); confirm,_=start_pm(3,(sequence,outcome),confirm_descriptor)
    words=[int.from_bytes(body_digest[i:i+8],'little') for i in range(0,32,8)]
    confirm_reply=pm_receive(3,(sequence,outcome),words)
    original_process=original['request'][0]
    if fault=='wrong PM coordinator': original_process=raw(4,0x901)
    coord=call(pm,[original_process,ctl(0xffffff00),0,0,0,0,0,0],
        [1,0,0,0] if fault=='coord close failed' else [0,0,0,0])
    if fault=='close before confirm':
        events.remove(coord)
        confirm_receive_event=next(event for event in events if event.get('type')=='completion_public_call' and event['frame']==pm and event['request'][0]>>48==1 and event['request'][0]&0xffffff==10 and event['result_bytes_hex'] is not None and int.from_bytes(bytes.fromhex(event['result_bytes_hex'])[16:20],'little')==3)
        events.insert(events.index(confirm_receive_event),coord)
    confirm_commit=pm_reply(confirm_reply,(sequence,outcome))
    call(asm,[confirm_descriptor,ctl(0xffffff00),0,0,0,0,0,0],[0,0,0,0])
    take(confirm,result_envelope((sequence,outcome)))
    if fault!='missing Empty Fetch':
        empty,_=start_pm(2,(0,0)); empty_reply=pm_receive(2,(0,0)); empty_commit=pm_reply(empty_reply,(0,0)); take(empty,result_envelope())
        if fault=='late Empty Reply':
            events.remove(empty_commit)
            empty_close=next(event for event in events if event.get('type')=='completion_public_call'
                and event['frame']==asm and event['request'][0]==empty
                and event['request'][0]>>48==3 and event['request'][1]&0xffffffff==0xffffff00)
            events.insert(events.index(empty_close)+1,empty_commit)
            sequence=0
            for event in events:
                if event.get('type') in ('completion_public_call','completion_wait'):
                    sequence+=1; event['sequence']=sequence
    if fault=='confirm before head':
        confirm_start=next(event for event in events if event.get('type')=='completion_public_call' and event['frame']==asm and event['request'][0]>>48==1 and event['request'][0]&0xffffff==6 and event['request'][1]&0xffffffff==3)
        cas_starts=[event for event in events if event.get('type')=='completion_public_call' and event['frame']==asm and event['request'][0]>>48==1 and event['request'][0]&0xffffff==3 and event['request'][1]&0xffffffff==9]
        events.remove(confirm_start); events.insert(events.index(cas_starts[-1]),confirm_start)
    if fault=='wrong body chunk':
        event=next(e for e in events if e.get('type')=='completion_public_call' and e['frame']==asm
            and e['request'][0]>>48==6 and e['request'][1]&0xffffffff==2 and e.get('result_bytes_hex'))
        chunk=bytearray.fromhex(event['result_bytes_hex']); chunk[0]^=1; event['result_bytes_hex']=bytes(chunk).hex()
    if fault=='close moved data':
        ready_receive=next(e for e in events if e.get('type')=='completion_public_call' and e['frame']==pm
            and e['request'][0]>>48==1 and e['request'][0]&0xffffff==10 and e['result_bytes_hex']
            and int.from_bytes(bytes.fromhex(e['result_bytes_hex'])[16:20],'little')==2
            and int.from_bytes(bytes.fromhex(e['result_bytes_hex'])[192:200],'little')==sequence)
        move_desc=next(e for e in events if e.get('type')=='completion_public_call' and e['frame']==pm
            and e['request'][0]>>48==4 and e['request'][1]&0xffffffff==1 and e['user_bytes_hex']
            and int.from_bytes(bytes.fromhex(e['user_bytes_hex'])[10:12],'little')==1)
        body_handle=int.from_bytes(bytes.fromhex(move_desc['user_bytes_hex'])[32:40],'little')
        event={'type':'completion_public_call','sequence':max(e['sequence'] for e in events if e.get('type') in ('completion_public_call','completion_wait'))+1,
            'frame':pm,'sepc_before':0xA0000,'sepc_after':0xA0004,'request':[body_handle,ctl(0xffffff00),0,0,0,0,0,0],
            'reply':[0,0,0,0],'user_bytes_hex':None,'result_bytes_hex':None}
        events.append(event)
    terminal_frame=asm if fault=='wrong completion frame' else pm
    events.append({'type':'ordinary_completion_consume_complete','frame':terminal_frame,'sepc':0x90000})
    if fault=='unknown event': events.insert(-3,{'type':'unexpected_completion_probe'})
    events.append({'type':'namespace_mainline_finish'}); events.append({'type':'ordinary_completion_consume_finish'})
    return events,pins,roots,fake_b3

class OrdinaryCompletionConsumeReducerTests(unittest.TestCase):
    def validate(self,fault=None):
        events,pins,roots,digest=completion_trace_fixture(fault)
        with mock.patch.object(HELPER,'validate_native_namespace_mainline_events'):
            HELPER.validate_ordinary_completion_consume_events(events,roots,pins,digest)

    def test_valid_durable_completion_protocol(self):
        self.validate()

    def test_raw_start_effect_free_wouldblock_retries_exact_request(self):
        events,pins,roots,digest=completion_trace_fixture()
        assembler=next(e['frame'] for e in events if e.get('type')=='ready_request' and e['role']==11)
        calls=[e for e in events if e.get('type')=='completion_public_call' and e['frame']==assembler]
        cas=[e for e in calls if e['request'][0]>>48==1 and e['request'][0]&0xffffff==3
             and e['request'][1]&0xffffffff==9]
        retry=cas[-1]; old=retry['request'][6]
        snapshot=next(e for e in calls if e['request'][0]>>48==4
                      and e['reply'][1]==old)
        close=next(e for e in calls if e['request'][0]==old
                   and e['request'][1]&0xffffffff==0xffffff00)
        refused_handle=(6<<48)|(1<<24)|0xabc
        refused_snapshot=copy.deepcopy(snapshot); refused_snapshot['reply'][1]=refused_handle
        refused=copy.deepcopy(retry); refused['request'][6]=refused_handle; refused['reply']=[10,0,0,0]
        refused_close=copy.deepcopy(close); refused_close['request'][0]=refused_handle
        at=events.index(snapshot)
        events[at:at]=[refused_snapshot,refused,refused_close]
        sequence=0
        for event in events:
            if event.get('type') in ('completion_public_call','completion_wait'):
                sequence+=1; event['sequence']=sequence
        with mock.patch.object(HELPER,'validate_native_namespace_mainline_events'):
            HELPER.validate_ordinary_completion_consume_events(events,roots,pins,digest)
            for event,key,value,message in (
                (refused,'reply',[6,0,0,0],'unique successful local Invocations'),
                (refused,'request',[*refused['request'][:4],refused['request'][4]+1,
                                    *refused['request'][5:]],'changed its original request'),
                (refused_close,'reply',[1,0,0,0],'retained or reused'),
            ):
                original=event[key]; event[key]=value
                with self.assertRaisesRegex(ValueError,message):
                    HELPER.validate_ordinary_completion_consume_events(events,roots,pins,digest)
                event[key]=original

    def test_restart_requires_exact_prior_head_in_cas_and_history_frame(self):
        prior=('ab'*32,22)
        events,pins,roots,digest=completion_trace_fixture(previous_head=prior)
        with mock.patch.object(HELPER,'validate_native_namespace_mainline_events'):
            self.assertEqual(HELPER.validate_ordinary_completion_consume_events(events,roots,pins,digest,prior)[1],13)
            with self.assertRaisesRegex(ValueError,'prior Head'):
                HELPER.validate_ordinary_completion_consume_events(events,roots,pins,digest)
            with self.assertRaisesRegex(ValueError,'prior Head'):
                HELPER.validate_ordinary_completion_consume_events(events,roots,pins,digest,('cd'*32,22))

    def test_final_empty_reply_may_be_observed_after_client_close(self):
        self.validate('late Empty Reply')

    def test_capinvoke_deadline_words_are_independent_of_inline_pair(self):
        events,pins,roots,digest=completion_trace_fixture()
        assembler=next(e['frame'] for e in events if e.get('type')=='ready_request' and e['role']==11)
        starts=[e for e in events if e.get('type')=='completion_public_call'
            and e.get('frame')==assembler and e['request'][0]>>48==1
            and e['request'][0]&0xffffff==6]
        self.assertTrue(starts)
        self.assertTrue(all(e['request'][2:4]==[9001,9] for e in starts))
        fetch=next(e for e in starts if e['request'][1]&0xffffffff==2 and e['request'][4:6]==[41,480])
        fetch['request'][2:4]=[0,0]
        with mock.patch.object(HELPER,'validate_native_namespace_mainline_events'):
            with self.assertRaisesRegex(ValueError,'finite deadline'):
                HELPER.validate_ordinary_completion_consume_events(events,roots,pins,digest)

    def test_invocation_start_and_wait_use_canonical_sdk_results(self):
        for field,value,accepted in ((None,None,True),(3,1<<32,True),(0,1,False),
                                     (1,1,False),(3,1,False),(3,2<<32,False)):
            with self.subTest(field=field,value=value):
                events,pins,roots,digest=completion_trace_fixture()
                wait=next(e for e in events if e.get('type')=='completion_wait')
                if field is not None: wait['reply'][field]=value
                with mock.patch.object(HELPER,'validate_native_namespace_mainline_events'):
                    if accepted:
                        HELPER.validate_ordinary_completion_consume_events(events,roots,pins,digest)
                    else:
                        with self.assertRaisesRegex(ValueError,'SDK observation'):
                            HELPER.validate_ordinary_completion_consume_events(events,roots,pins,digest)
        events,pins,roots,digest=completion_trace_fixture()
        assembler=next(e['frame'] for e in events if e.get('type')=='ready_request' and e['role']==11)
        start=next(e for e in events if e.get('type')=='completion_public_call'
            and e['frame']==assembler and e['request'][0]>>48==1
            and e['request'][0]&0xffffff==6)
        start['reply'][2]=1
        with mock.patch.object(HELPER,'validate_native_namespace_mainline_events'):
            with self.assertRaisesRegex(ValueError,'canonical successful Invocation result'):
                HELPER.validate_ordinary_completion_consume_events(events,roots,pins,digest)

    def test_terminal_order_uses_one_global_event_timeline(self):
        events,pins,roots,digest=completion_trace_fixture()
        assembler=next(e['frame'] for e in events if e.get('type')=='ready_request' and e['role']==11)
        calls=[e for e in events if e.get('type')=='completion_public_call']
        empty_start=max((e for e in calls if e['frame']==assembler
            and e['request'][0]>>48==1 and e['request'][0]&0xffffff==6
            and e['request'][1]&0xffffffff==2 and e['request'][4:6]==[0,0]),
            key=events.index)
        empty_inv=empty_start['reply'][1]
        empty_take=next(e for e in calls if e['frame']==assembler and e['request'][0]==empty_inv
            and e['request'][0]>>48==3 and e['request'][1]&0xffffffff==2)
        empty_close=next(e for e in calls if e['frame']==assembler and e['request'][0]==empty_inv
            and e['request'][0]>>48==3 and e['request'][1]&0xffffffff==0xffffff00)
        terminal=dict(events[-3:][0])
        # This duplicate marker precedes the close while the actual terminal
        # marker remains after it. The old mixed-list comparison compressed
        # calls but used a full-event index, so it incorrectly accepted order.
        events.insert(events.index(empty_close),terminal)
        self.assertLess(calls.index(empty_take),calls.index(empty_close))
        self.assertLess(calls.index(empty_close),events.index(events[-4]))
        with mock.patch.object(HELPER,'validate_native_namespace_mainline_events'):
            with self.assertRaisesRegex(ValueError,'successor Empty Fetch was taken and closed'):
                HELPER.validate_ordinary_completion_consume_events(events,roots,pins,digest)

    def test_zero_effect_prefix_can_precede_ready_record(self):
        self.validate('prefix empty')
        self.validate('prefix wouldblock')

    def test_observer_routes_namespace_and_completion_calls_after_probe(self):
        import ast
        tree=ast.parse(HELPER.NAMESPACE_EXTENSION)
        names={'namespace_raw_kind','namespace_raw_slot','namespace_raw_generation',
               'namespace_provider_relevant','namespace_call_domain','namespace_relevant',
               'namespace_completion_remember_start','namespace_completion_remember_snapshot',
               'namespace_completion_wait_relevant'}
        module=ast.Module(body=[node for node in tree.body
            if isinstance(node,(ast.FunctionDef,ast.AsyncFunctionDef)) and node.name in names],type_ignores=[])
        state={'role_frames':{11:0x111100,1:0x111000},'completion_enabled':True,
            'completion_probe_active':True,'completion_tracking':True,'completion_empty_close_seen':False,
            'namespace_provider_cursor':None,'namespace_provider_receive_pending':{},
            'completion_probe_invocations':{},'completion_probe_clients':[],
            'completion_probe_buffers':set(),'completion_probe_reply':None,
            'completion_probe_snapshot_handles':set(),'completion_probe_confirm_pending':False,
            'completion_process_raw':0,'namespace_child_frames':set(),'namespace_complete':False,
            'namespace_exit_seen':True}
        exec(compile(module,'namespace-observer-harness','exec'),state)
        def raw(kind,slot): return (kind<<48)|(1<<24)|slot
        def call(target,operation,a=0,b=0,ticks=0,epoch=0,descriptor=0,reserved=0):
            return [target,operation,a,b,ticks,epoch,descriptor,reserved]
        asm=state['role_frames'][11]
        receive=call(raw(1,7),0,0,0,77,3,0,0)
        self.assertTrue(state['namespace_relevant'](asm,receive))
        self.assertEqual(state['namespace_call_domain'](asm,receive),'namespace')
        state['namespace_provider_cursor']={'call_identity':(7,9),'path_buffer':raw(6,0x21),
            'reply_raw':raw(2,0x22),'reply_done':False,'descriptor_buffer':raw(6,0x23)}
        cursor_calls=[
            call(raw(13,1),3,0,0,7,9,0,0),
            call(raw(6,0x21),2,0,0,0x800000,64,0,0),
            call(raw(4,1),1,0,0,0x810000,72,0,0),
            call(raw(2,0x22),1,0,0,0x820000,72,raw(6,0x23),0),
        ]
        for request in cursor_calls:
            self.assertTrue(state['namespace_relevant'](asm,request))
            self.assertEqual(state['namespace_call_domain'](asm,request),'namespace')
        state['namespace_provider_cursor']['reply_done']=True
        close_path=call(raw(6,0x23),0xffffff00)
        self.assertTrue(state['namespace_relevant'](asm,close_path))
        self.assertEqual(state['namespace_call_domain'](asm,close_path),'namespace')
        state['namespace_complete']=True
        self.assertFalse(state['namespace_relevant'](asm,receive))

        pm_start=call(raw(1,6),2,9001,9,77,3,0,0)
        raw_start=call(raw(1,3),5,51,1392,77,3,raw(6,0x30),0)
        self.assertTrue(state['namespace_relevant'](asm,pm_start))
        self.assertTrue(state['namespace_relevant'](asm,raw_start))
        self.assertEqual(state['namespace_call_domain'](asm,pm_start),'completion')
        self.assertEqual(state['namespace_call_domain'](asm,raw_start),'completion')
        pm_inv,raw_inv=raw(3,0x31),raw(3,0x32)
        pm_client={'operation':2,'pair':(77,3),'deadline':(9001,9),'invocation':None}
        state['completion_probe_clients'].append(pm_client)
        state['namespace_completion_remember_start'](asm,pm_start,[0,pm_inv,0,0],
            {'completion_client':pm_client})
        state['namespace_completion_remember_start'](asm,raw_start,[0,raw_inv,0,0])
        self.assertEqual(state['completion_probe_invocations'][pm_inv]['family'],'pm')
        self.assertEqual(state['completion_probe_invocations'][raw_inv]['family'],'raw')
        self.assertEqual(len(state['completion_probe_clients']),1)
        descriptor_snapshot=call(raw(4,1),1,0,0,0x830000,64,0,0)
        self.assertTrue(state['namespace_relevant'](asm,descriptor_snapshot))
        self.assertEqual(state['namespace_call_domain'](asm,descriptor_snapshot),'completion')
        descriptor_buffer=raw(6,0x33)
        state['namespace_completion_remember_snapshot'](asm,'completion',[0,descriptor_buffer,64,0])
        descriptor_close=call(descriptor_buffer,0xffffff00)
        self.assertTrue(state['namespace_relevant'](asm,descriptor_close))
        wait=call(0,0,0,raw_inv,1,0,0,1)
        self.assertTrue(state['namespace_completion_wait_relevant'](asm,wait))
        take=call(raw(3,0x32),2,0,0,0x840000,48,0,0)
        invocation_close=call(raw(3,0x32),0xffffff00)
        self.assertTrue(state['namespace_relevant'](asm,take))
        self.assertTrue(state['namespace_relevant'](asm,invocation_close))
        state['completion_empty_close_seen']=True
        self.assertFalse(state['namespace_relevant'](asm,raw_start))

    def test_pm_mm_basic_fallback_is_only_suppressed_for_active_pm_call(self):
        import ast, types
        tree=ast.parse(HELPER.NAMESPACE_EXTENSION)
        node=next(item for item in tree.body if isinstance(item,ast.FunctionDef)
            and item.name=='namespace_observe_capability')
        module=ast.Module(body=[node],type_ignores=[])
        class Hook:
            enabled=True
        base=0x1000; pm=0x5000; assembler=0x6000
        request=[(4<<48)|(1<<24),1|(1<<32)|(2<<40),9001,9,0x8000,64,0,0]
        state={'all_replies':True,'runtime_uaccess_checked':True,'base':base,
            'cfg':{'symbols':{'mm_capability':0x300,'uaccess_copy':0x400,'uaccess_success':0x500}},
            'pc':base+0x200,'frame':pm,'request':request,'role_frames':{1:pm,11:assembler},
            'namespace_recent_public_calls':[],'namespace_pending':{},'namespace_child_frames':set(),
            'namespace_relevant':lambda frame,req:True,'namespace_call_domain':lambda frame,req:'completion',
            'namespace_provider_relevant':lambda frame,req:False,'completion_enabled':True,
            'completion_probe_active':True,'completion_probe_reply':None,
            'namespace_uaccess_frame':None,'namespace_uaccess_entry':None,
            'namespace_uaccess_success':None,'namespace_copy_start':None,
            'namespace_provider_receive_pending':{},'namespace_provider_cursor':None,
            'namespace_sequence':0,'namespace_capability_bps':[],
            'current_frame':lambda:state['frame'],'public_call':lambda frame:list(state['request']),
            'word':lambda address:0x1000,'BP':Hook,
            'gdb':types.SimpleNamespace(parse_and_eval=lambda name:state['pc'])}
        exec(compile(module,'pm-mm-fallback-harness','exec'),state)
        observe=state['namespace_observe_capability']

        # The PM entry owns the call. Its internal MM-basic fallback sees the
        # same frame/request and is suppressed without creating a second entry.
        self.assertFalse(observe())
        original=state['namespace_pending'][pm]
        self.assertEqual(len(state['namespace_recent_public_calls']),1)
        state['pc']=base+0x300
        self.assertFalse(observe())
        self.assertIs(state['namespace_pending'][pm],original)
        self.assertEqual(len(state['namespace_recent_public_calls']),1)
        state['request']=list(request); state['request'][5]+=1
        with self.assertRaisesRegex(ValueError,'fallback changed the active public call'):
            observe()
        state['request']=request

        # A second PM entry is still a duplicate and remains a hard failure.
        state['pc']=base+0x200
        with self.assertRaisesRegex(ValueError,'overlapping Namespace call'):
            observe()

        # MM-basic calls outside the PM frame retain their ordinary observation.
        other=0x7000; state['frame']=other; state['pc']=base+0x300
        self.assertFalse(observe())
        self.assertIn(other,state['namespace_pending'])

    def test_namespace_completion_hook_arms_once_on_ninth_ready_restore(self):
        import ast
        ordinary_tree=ast.parse(HELPER.ORDINARY_EXTENSION)
        namespace_tree=ast.parse(HELPER.NAMESPACE_EXTENSION)
        wanted={'restored','namespace_entry','namespace_observe_capability',
                'namespace_raw_kind','namespace_raw_generation','namespace_provider_relevant',
                'namespace_call_domain','namespace_relevant'}
        nodes=[node for node in ordinary_tree.body+namespace_tree.body
            if isinstance(node,ast.FunctionDef) and node.name in wanted]
        module=ast.Module(body=nodes,type_ignores=[])
        calls=[]
        class Breakpoint:
            def __init__(self,address,callback,**options):
                self.address='*'+hex(address); self.callback=callback; self.enabled=True
                calls.append(self)
            def stop(self):
                return self.callback() if self.enabled else False
        frame=0x2200
        raw_endpoint=(1<<48)|(1<<24)|6
        request=[raw_endpoint,2,0,0,77,3,0,0]
        state={'BP':Breakpoint,'base':0x1000,'cfg':{'symbols':{
                    'public_dispatch':0x200,'process_exit':0x280,'wait':0x2c0,
                    'pm_capability':0x300,'ordinary_capability':0x400,
                    'mm_capability':0x380}},
            'namespace_old_entry':lambda:False,'namespace_progress_bp':None,
            'namespace_public_dispatch':lambda:False,'namespace_process_exit':lambda:False,
            'namespace_wait_observe':lambda:False,
            'namespace_capability_bps':[],'completion_enabled':True,
            'capability_bps':[],'pending':(11,frame,0x1000),'all_replies':False,
            'old_restored':None,'role_frames':{11:frame},'runtime_uaccess_checked':True,
            'current_frame':lambda:frame,'public_call':lambda _:request,
            'word':lambda address:0x1000,'namespace_recent_public_calls':[],
            'namespace_child_frames':set(),'namespace_pending':{},'namespace_sequence':0,
            'namespace_provider_receive_pending':{},'namespace_provider_cursor':None,
            'namespace_complete':False,'namespace_exit_seen':True,
            'completion_empty_close_seen':False,'completion_probe_invocations':{},
            'completion_probe_clients':[],
            'completion_probe_buffers':set(),'completion_probe_active':False,
            'completion_tracking':False,'completion_probe_reply':None,
            'completion_probe_confirm_pending':False,'completion_process_raw':0,
            'completion_enabled':True}
        def restore_ninth_ready():
            state['pending']=None; state['all_replies']=True; return False
        state['old_restored']=restore_ninth_ready
        exec(compile(module,'namespace-ready-hook-harness','exec'),state)
        state['observe_capability']=state['namespace_observe_capability']
        state['namespace_entry']()
        self.assertEqual([bp for bp in calls if bp.address=='*0x1400'],[])
        state['restored']()
        ordinary=[bp for bp in calls if bp.address=='*0x1400']
        self.assertEqual(len(ordinary),1)
        self.assertTrue(ordinary[0].enabled)
        self.assertIs(ordinary[0].callback,state['namespace_observe_capability'])
        self.assertFalse(ordinary[0].stop())
        self.assertEqual(state['namespace_pending'][frame]['domain'],'completion')
        self.assertEqual(state['namespace_pending'][frame]['request'],request)

    def test_candidate_pm_receive_requires_exact_three_part_public_copy(self):
        import ast, types
        tree=ast.parse(HELPER.NAMESPACE_EXTENSION)
        names={'namespace_raw_kind','namespace_uaccess_begin','namespace_uaccess_done','namespace_restored',
               'namespace_completion_remember_start','namespace_observe_capability'}
        module=ast.Module(body=[node for node in tree.body
            if isinstance(node,ast.FunctionDef) and node.name in names],type_ignores=[])
        def run(operation,parts,matching=True,reported_length=296,probe_clients=None):
            frame=0x3200; assembler=0x4200; user=0x8000; reply_raw=(2<<48)|(1<<24)|0x22
            length=296; pair=(0x12340001,0x56780002)
            body=bytearray(length); body[0:4]=(3).to_bytes(4,'little')
            body[4:6]=(192).to_bytes(2,'little'); body[6:8]=(1).to_bytes(2,'little')
            body[8:12]=length.to_bytes(4,'little'); body[16:20]=operation.to_bytes(4,'little')
            body[192:200]=pair[0].to_bytes(8,'little'); body[200:208]=pair[1].to_bytes(8,'little')
            reads=[]; memory={}; registers={}; events=[]
            class Hook: enabled=True
            request=[(1<<48)|(1<<24)|10,0,9001,9,user,1280,0,0]
            state={'capture':{'direction':1,'user':user,'limit':1280,
                    'bytes':bytearray(1280),'covered':bytearray(1280),
                    'candidate_pm_receive':True},
                'candidate_receive_state':{'step':0,'valid':True,'revision':None,
                    'total':None,'operation':None,'middle':None,'final':None},
                'candidate_receive_hex':None,
                'request':request,'frame':frame,'domain':'completion_candidate_receive',
                'sepc_before':0x1000,'user_bytes_hex':None}
            namespace_pending={frame:state}
            def put_bytes(address,data):
                memory.update({address+i:value for i,value in enumerate(data)})
            def read_memory(address,count):
                reads.append(count)
                return bytes(memory[address+i] for i in range(count))
            gdb=types.SimpleNamespace(parse_and_eval=lambda name:registers[name],
                selected_inferior=lambda:types.SimpleNamespace(read_memory=read_memory))
            def word(address):
                if address==frame+0x100: return 0x1004
                if address==frame+80: return 0
                if address==frame+88: return reply_raw
                if address==frame+96: return reported_length
                if address==frame+104: return 0
                return 0
            env={'gdb':gdb,'namespace_pending':namespace_pending,
                'namespace_uaccess_frame':frame,'namespace_copy_start':None,
                'namespace_sequence':0,'namespace_post_nine':True,
                'namespace_recent_public_calls':[],'namespace_wait_pending':{},
                'namespace_ack_seen':False,'namespace_post_ack_seen':False,
                'namespace_provider_cursor':None,'namespace_provider_receive_pending':{},
                'namespace_child_frames':set(),'namespace_exit_seen':True,
                'namespace_uaccess_entry':Hook(),'namespace_uaccess_success':Hook(),
                'completion_enabled':True,'completion_tracking':False,
                'completion_sequence':0,'completion_probe_clients':(probe_clients if probe_clients is not None else
                    ([{'operation':operation,'pair':pair,'deadline':(9001,9),
                      'invocation':0x9911}] if matching and operation in (2,3) else [])),
                'completion_probe_reply':None,'completion_probe_confirm_pending':False,
                'completion_process_raw':0,'completion_confirm_seen':False,
                'completion_empty_invocation':None,'completion_empty_close_seen':False,
                'completion_final_restore':False,'completion_probe_active':True,
                'completion_probe_invocations':{},'completion_probe_buffers':set(),
                'completion_probe_snapshot_handles':set(),'namespace_complete':False,
                'namespace_public_progress_restored':lambda _:None,
                'namespace_completion_remember_start':lambda *args:None,
                'namespace_completion_remember_snapshot':lambda *args:None,
                'namespace_capability_bps':[],'role_frames':{1:frame,11:assembler},
                'current_frame':lambda:frame,'word':word,'emit':events.append,
                'ordinary_restored':lambda:False,
                'namespace_raw_kind':lambda raw:(raw>>48)&0xffff}
            exec(compile(module,'candidate-receive-harness','exec'),env)
            env['namespace_pending']=namespace_pending
            for offset,chunk in parts:
                kernel=0x5000+len(reads)*0x1000
                put_bytes(kernel,chunk)
                count=len(chunk); copy_user=user+offset
                registers.update({'$a0':kernel,'$a1':copy_user,'$a2':count,'$a3':1})
                self.assertFalse(env['namespace_uaccess_begin']())
                registers.update({'$a0':kernel+count,'$a1':copy_user+count,'$a2':0,'$a3':1})
                self.assertFalse(env['namespace_uaccess_done']())
            self.assertFalse(env['namespace_restored']())
            return env,events,reads,frame,body

        def good_parts(body): return [(0,bytes(4)),(4,bytes(body[4:])),(0,bytes(body[:4]))]
        start_body=bytearray(296); start_body[0:4]=(3).to_bytes(4,'little')
        start_body[4:6]=(192).to_bytes(2,'little'); start_body[6:8]=(1).to_bytes(2,'little')
        start_body[8:12]=(296).to_bytes(4,'little'); start_body[16:20]=(1).to_bytes(4,'little')
        start_body[28:32]=(9).to_bytes(4,'little'); start_body[32:40]=(9001).to_bytes(8,'little')
        env,events,reads,_,_=run(1,good_parts(start_body))
        self.assertEqual(reads,[4,20,4])
        self.assertFalse(events)
        self.assertIsNone(env['namespace_uaccess_frame'])
        self.assertFalse(env['namespace_uaccess_entry'].enabled)
        self.assertFalse(env['namespace_uaccess_success'].enabled)

        for operation in (2,3):
            body=bytearray(start_body); body[16:20]=operation.to_bytes(4,'little')
            body[192:200]=(0x12340001).to_bytes(8,'little')
            body[200:208]=(0x56780002).to_bytes(8,'little')
            env,events,reads,_,_=run(operation,good_parts(body))
            self.assertEqual(reads,[4,20,292,4])
            self.assertEqual(len(events),1)
            self.assertEqual(events[0]['type'],'completion_public_call')
            self.assertEqual(set(events[0]),{'type','sequence','frame','sepc_before',
                'sepc_after','request','reply','user_bytes_hex','result_bytes_hex'})
            self.assertEqual(events[0]['result_bytes_hex'],bytes(body).hex())

        body=bytearray(start_body); body[16:20]=(2).to_bytes(4,'little')
        body[192:200]=(0x12340001).to_bytes(8,'little'); body[200:208]=(0x56780002).to_bytes(8,'little')
        invalid=[[(0,bytes(body))],
            [(4,bytes(body[4:])),(0,bytes(body[:4])),(0,bytes(body[:4]))],
            good_parts(body)[:2],
            [(0,b'\x02\x00\x00\x00'),(4,bytes(body[4:])),(0,b'\x03\x00\x00\x00')],
            [(0,b'\x03\x00\x00\x00'),(4,bytes(body[4:])),(0,b'\x03\x00\x00\x00')],
            [(0,bytes(body[:4])),(4,bytes(body[4:-1])),(0,bytes(body[:4]))],
            [(0,bytes(4)),(4,bytes(body[4:])),(0,b'\x02\x00\x00\x00')]]
        for parts in invalid:
            with self.subTest(parts=[(offset,len(data)) for offset,data in parts]):
                env,events,_,_,_=run(2,parts)
                self.assertFalse(events)
                self.assertIsNone(env['namespace_uaccess_frame'])
        _,events,_,_,_=run(2,good_parts(body),reported_length=295)
        self.assertFalse(events)
        env,events,_,_,_=run(2,good_parts(body),matching=False)
        self.assertFalse(events)
        wrong_deadline=bytearray(body); wrong_deadline[32:40]=(9002).to_bytes(8,'little')
        env,events,_,_,_=run(2,good_parts(wrong_deadline))
        self.assertFalse(events)

        import ast
        tree=ast.parse(HELPER.NAMESPACE_EXTENSION)
        entry_names={'namespace_raw_kind','namespace_completion_remember_start','namespace_observe_capability',
                     'namespace_restored'}
        entry_module=ast.Module(body=[node for node in tree.body
            if isinstance(node,ast.FunctionDef) and node.name in entry_names],type_ignores=[])
        asm=0x4200; pm=0x3200; pair=(0x12340001,480); deadline=(9001,9)
        request=[(1<<48)|(1<<24)|6,2,deadline[0],deadline[1],pair[0],pair[1],0,0]
        emitted=[]
        env={'all_replies':True,'runtime_uaccess_checked':True,'role_frames':{11:asm,1:pm},
            'completion_enabled':True,'completion_tracking':True,'completion_probe_active':False,
            'completion_probe_clients':[],'completion_probe_invocations':{},'namespace_pending':{},
            'namespace_recent_public_calls':[],'namespace_child_frames':set(),
            'namespace_uaccess_frame':None,'namespace_uaccess_entry':None,'namespace_uaccess_success':None,
            'namespace_provider_receive_pending':{},'namespace_sequence':0,
            'namespace_provider_cursor':None,
            'namespace_wait_pending':{},'namespace_post_nine':True,'namespace_complete':False,
            'namespace_ack_seen':False,'namespace_post_ack_seen':False,'namespace_copy_start':None,
            'completion_empty_invocation':None,'completion_empty_close_seen':False,
            'completion_final_restore':False,'completion_sequence':0,'completion_probe_reply':None,
            'completion_probe_confirm_pending':False,'completion_process_raw':0,
            'completion_confirm_seen':False,
            'namespace_public_progress_restored':lambda frame:None,
            'ordinary_restored':lambda:False,'emit':emitted.append,
            'namespace_relevant':lambda frame,req:True,
            'namespace_call_domain':lambda frame,req:'completion',
            'namespace_provider_relevant':lambda frame,req:False,
            'current_frame':lambda:asm,'public_call':lambda frame:request,
            'word':lambda address:({asm+0x100:0x1000,asm+80:0,asm+88:(3<<48)|(1<<24)|0x77,
                                   asm+96:0,asm+104:0}.get(address,0)),
            'namespace_raw_kind':lambda raw:(raw>>48)&0xffff,
            'namespace_raw_slot':lambda raw:raw&0xffffff,
            'namespace_raw_generation':lambda raw:(raw>>24)&0xffffff,
            'BP':lambda *args:None}
        exec(compile(entry_module,'entry-before-restore-harness','exec'),env)
        self.assertFalse(env['namespace_observe_capability']())
        self.assertEqual(len(env['completion_probe_clients']),1)
        client=env['completion_probe_clients'][0]
        self.assertEqual(client,{'operation':2,'pair':pair,'deadline':deadline,'invocation':None})

        receive_body=bytearray(296)
        receive_body[0:4]=(3).to_bytes(4,'little')
        receive_body[4:6]=(192).to_bytes(2,'little'); receive_body[6:8]=(1).to_bytes(2,'little')
        receive_body[8:12]=(296).to_bytes(4,'little'); receive_body[16:20]=(2).to_bytes(4,'little')
        receive_body[28:32]=deadline[1].to_bytes(4,'little'); receive_body[32:40]=deadline[0].to_bytes(8,'little')
        receive_body[192:200]=pair[0].to_bytes(8,'little'); receive_body[200:208]=pair[1].to_bytes(8,'little')
        parts=[(0,bytes(4)),(4,bytes(receive_body[4:])),(0,bytes(receive_body[:4]))]
        receive_env,events,_,_,_=run(2,parts,probe_clients=env['completion_probe_clients'])
        self.assertEqual(len(events),1)
        self.assertEqual(events[0]['result_bytes_hex'],bytes(receive_body).hex())
        self.assertEqual(env['completion_probe_clients'],[])

        self.assertFalse(env['namespace_restored']())
        self.assertEqual(env['completion_probe_clients'],[])
        self.assertEqual(len(env['completion_probe_invocations']),1)
        meta=next(iter(env['completion_probe_invocations'].values()))
        self.assertEqual((meta['operation'],meta['pair'],meta['deadline']),(2,pair,deadline))
        self.assertEqual(len(emitted),1)
        self.assertEqual(set(emitted[0]),{'type','sequence','frame','sepc_before','sepc_after',
            'request','reply','user_bytes_hex','result_bytes_hex'})

    def test_adversarial_completion_protocol_gates(self):
        for fault in ('wrong sequence','wrong outcome','wrong digest','head CAS failed','confirm before head','close before confirm','missing Empty Fetch','coord close failed','move bad grant','move bad budget','raw close failed','missing raw close',
                      'history hash mismatch','origin mismatch','CAS ref sequence mismatch','CAS bad attachment offset','begin bad attachment offset','wrong PM coordinator',
                      'wrong body chunk','close moved data','wrong completion frame','unknown event'):
            with self.subTest(fault=fault):
                events,pins,roots,digest=completion_trace_fixture(fault)
                assembler=next(e['frame'] for e in events if e.get('type')=='ready_request' and e['role']==11)
                if fault=='wrong sequence':
                    event=next(e for e in events if e.get('type')=='completion_public_call' and e['frame']==assembler and e['request'][0]>>48==1 and e['request'][0]&0xffffff==6 and e['request'][1]&0xffffffff==2)
                    event['request'][4]+=1
                if fault=='wrong outcome':
                    event=next(e for e in events if e.get('type')=='completion_public_call' and e['frame']==assembler and e['request'][0]>>48==3 and e['request'][1]&0xffffffff==2 and e['result_bytes_hex'] is not None)
                    data=bytearray.fromhex(event['result_bytes_hex']); data[40]^=1; event['result_bytes_hex']=bytes(data).hex()
                with mock.patch.object(HELPER,'validate_native_namespace_mainline_events'):
                    with self.assertRaises(ValueError):
                        HELPER.validate_ordinary_completion_consume_events(events,roots,pins,digest)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(add_help=False)
    parser.add_argument('--helper', type=Path, default=DEFAULT_HELPER,
                        help='path to verify-formal-m1-system-qemu.py')
    options, remaining = parser.parse_known_args()
    HELPER_PATH = options.helper.resolve(strict=True)
    HELPER = load_helper(HELPER_PATH)
    sys.argv = [sys.argv[0], *remaining]
    unittest.main()
