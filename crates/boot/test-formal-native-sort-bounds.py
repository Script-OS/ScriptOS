#!/usr/bin/env python3
import importlib.util
import os
from pathlib import Path
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location(
    "bounds", Path(__file__).with_name("formal-native-sort-bounds.py")
)
bounds = importlib.util.module_from_spec(spec)
spec.loader.exec_module(bounds)


def symbol(algorithm, element):
    return "core4sort" + algorithm + element + "19package_native_core"


def audit_symbol(algorithm, element="Ahj290_", key="y"):
    return ("core4sort" + algorithm + element + "20sort_unstable_by_key" + key
            + "NCNv24scriptos_system_services17audit_persistence13select_prefix")


class SortBoundsTests(unittest.TestCase):
    def test_service_configuration_bounds_match_checked_client_slots(self):
        def name(algorithm, element="ServiceClientBinding", key="TmAhj20_tmE"):
            return ("core4sort" + algorithm + "6shared16service_bindings20" + element
                    + "20sort_unstable_by_key" + key
                    + "24scriptos_system_services17assembler_catalog"
                    + "15CollectedLaunch21service_configuration")
        self.assertEqual(bounds.service_configuration_sort_bound(
            name("8unstable9quicksort9quicksort")), 23)
        self.assertEqual(bounds.service_configuration_sort_bound(
            name("6shared5pivot11median3_rec")), 3)
        for symbol in (name("6stable9quicksort9quicksort"),
                       name("8unstable9quicksort9quicksort", element="Other"),
                       name("8unstable9quicksort9quicksort", key="y")):
            with self.assertRaises(ValueError):
                bounds.service_configuration_sort_bound(symbol)
        self.assertIsNone(bounds.service_configuration_sort_bound("unrelated"))

    def test_table_specific_quicksort_bounds(self):
        for kind in ("14native_dynamic12ImportSymbol", "14native_dynamic12ExportSymbol",
                     "11native_load10Relocation"):
            self.assertEqual(bounds.sort_bound(symbol("8unstable9quicksort9quicksort", kind)), 25)
        self.assertEqual(bounds.sort_bound(symbol("8unstable9quicksort9quicksort", "TyyE")), 29)

    def test_pivot_bound_includes_terminal_frame(self):
        for kind in ("14native_dynamic12ImportSymbol", "TyyE"):
            self.assertEqual(bounds.sort_bound(symbol("6shared5pivot11median3_rec", kind)), 4)

    def test_other_types_and_algorithms_are_not_authorized(self):
        for algorithm, kind in (("8unstable9quicksort9quicksort", "NewType"),
                                ("6stable9quicksort9quicksort", "TyyE")):
            with self.assertRaises(ValueError):
                bounds.sort_bound(symbol(algorithm, kind))

    def test_other_recursion_gets_no_exemption(self):
        graph = "CALL\tunknown\tunknown\n"
        self.assertEqual(bounds.checked_bounds(graph, Path("missing"), Path("missing")), [])

    def test_source_drift_refuses_bounds(self):
        name = symbol("8unstable9quicksort9quicksort", "TyyE")
        graph = f"CALL\t{name}.llvm.12\t{name}\n"
        with patch.object(Path, "read_bytes", return_value=b"changed"):
            with self.assertRaisesRegex(ValueError, "proof input changed"):
                bounds.checked_bounds(graph, Path("rust"), Path("repo"))

    def test_mm_complete_input_and_caller_alias_drift_refuse_original_bounds(self):
        import subprocess
        repo = Path(os.environ.get("FORMAL_SOURCE_ROOT", Path(__file__).resolve().parents[2]))
        sysroot = Path(subprocess.check_output(
            [os.environ.get("FORMAL_RUSTC_BIN", "rustc"), "--print", "sysroot"], text=True
        ).strip())
        name = symbol("8unstable9quicksort9quicksort", "TyyE")
        graph = f"CALL\t{name}\t{name}\n"
        self.assertEqual(len(bounds.checked_bounds(graph, sysroot, repo)), 1)
        read_bytes = Path.read_bytes
        for relative, before, after in (
            ("crates/system-services/src/mm_ordinary_input.rs", b"check_complete_catalog(", b"check_only_selected_catalog("),
            ("crates/system-services/src/mm_registry_ordinary.rs", b"crate::mm_ordinary_input::check(", b"wrapper::unchecked("),
            ("crates/system-services/src/assembler_runtime.rs", b"profile.system()", b"!profile.system()"),
            ("crates/shared/src/namespace.rs", b"READ_MAX_BYTES: u64 = 480;", b"READ_MAX_BYTES: u64 = 960;"),
            ("crates/shared/src/lib.rs", b"pub mod namespace;", b'#[path = "other_namespace.rs"]\npub mod namespace;'),
            ("crates/system-services/src/assembler_namespace.rs", b"MAX_PATH_COMPONENTS: usize = MAX_PATH_BYTES / 2;", b"MAX_PATH_COMPONENTS: usize = MAX_PATH_BYTES;"),
            ("crates/runtime-native/src/lib.rs", b"pub mod namespace;", b'#[path = "other_namespace_client.rs"]\npub mod namespace;'),
            ("crates/system-services/src/lib.rs", b"pub mod mm_ordinary_input;", b'#[path = "other.rs"]\npub mod mm_ordinary_input;'),
        ):
            def changed(path):
                data = read_bytes(path)
                if path == repo / relative:
                    self.assertIn(before, data)
                    return data.replace(before, after)
                return data
            with patch.object(Path, "read_bytes", changed):
                with self.assertRaisesRegex(ValueError, "Native sort proof input changed"):
                    bounds.checked_bounds(graph, sysroot, repo)

    def test_audit_type_key_and_algorithm_are_specific(self):
        for name in (
            audit_symbol("8unstable9quicksort9quicksort", element="Ahj291_"),
            audit_symbol("8unstable9quicksort9quicksort", element="UnknownAhj290_"),
            audit_symbol("8unstable9quicksort9quicksort", key="m"),
            audit_symbol("6stable9quicksort9quicksort"),
        ):
            with self.assertRaises(ValueError):
                bounds.audit_sort_bound(name)
        self.assertIsNone(bounds.audit_sort_bound("core4sort24scriptos_system_servicesOther"))

    def test_completion_module_and_binding_cannot_inherit_a_sort_bound(self):
        import subprocess
        repo = Path(os.environ.get("FORMAL_SOURCE_ROOT", Path(__file__).resolve().parents[2]))
        sysroot = Path(subprocess.check_output(
            [os.environ.get("FORMAL_RUSTC_BIN", "rustc"), "--print", "sysroot"], text=True
        ).strip())
        read_bytes = Path.read_bytes
        for name in (symbol("8unstable9quicksort9quicksort", "TyyE"),
                     audit_symbol("8unstable9quicksort9quicksort")):
            graph = f"CALL\t{name}\t{name}\n"
            self.assertEqual(len(bounds.checked_bounds(graph, sysroot, repo)), 1)
            for relative, before, after in (
                ("crates/shared/src/completion_record.rs", b"use crate::kernel_abi::",
                 b"pub fn unbounded_sort(rows: &mut [(u64, u64)]) { rows.sort_unstable(); }\nuse crate::kernel_abi::"),
                ("crates/system-services/src/assembler_completion.rs", b"pub fn history_head_key()",
                 b"pub fn unbounded_sort() { let mut rows = [(0u64, 0u64)]; rows.sort_unstable(); }\npub fn history_head_key()"),
                ("crates/shared/src/lib.rs", b"pub mod completion_record;",
                 b'#[path = "other_completion.rs"]\npub mod completion_record;'),
            ):
                def changed(path):
                    data = read_bytes(path)
                    if path == repo / relative:
                        self.assertIn(before, data)
                        return data.replace(before, after)
                    return data
                with patch.object(Path, "read_bytes", changed):
                    with self.assertRaisesRegex(ValueError, "Native sort proof input changed"):
                        bounds.checked_bounds(graph, sysroot, repo)

    def test_audit_bounds_include_terminal_frames(self):
        self.assertEqual(bounds.audit_sort_bound(audit_symbol("8unstable9quicksort9quicksort")), 23)
        self.assertEqual(bounds.audit_sort_bound(audit_symbol("6shared5pivot11median3_rec")), 3)

    def test_audit_source_length_guard_and_capacity_drift_refuse_bounds(self):
        repo = Path(os.environ.get("FORMAL_SOURCE_ROOT", Path(__file__).resolve().parents[2]))
        import subprocess
        sysroot = Path(subprocess.check_output(
            [os.environ.get("FORMAL_RUSTC_BIN", "rustc"), "--print", "sysroot"], text=True
        ).strip())
        name = audit_symbol("8unstable9quicksort9quicksort")
        graph = f"CALL\t{name}\t{name}\n"
        self.assertEqual(len(bounds.checked_bounds(graph, sysroot, repo)), 1)
        read_bytes = Path.read_bytes
        for filename, before, after in (
            ("audit_persistence.rs", "records.len() >", "records.len() <"),
            ("system_boot.rs", "AUDIT_SPOOL_RECORD_CAPACITY: u64 = 2048;",
             "AUDIT_SPOOL_RECORD_CAPACITY: u64 = 4096;"),
        ):
            def changed(path, *args, **kwargs):
                data = read_bytes(path, *args, **kwargs)
                return data.replace(before.encode(), after.encode()) if path.name == filename else data
            with patch.object(Path, "read_bytes", changed):
                with self.assertRaisesRegex(ValueError, "Audit sort proof input changed"):
                    bounds.checked_bounds(graph, sysroot, repo)

    def test_audit_record_checkpoint_and_entry_drift_refuse_bounds(self):
        repo = Path(os.environ.get("FORMAL_SOURCE_ROOT", Path(__file__).resolve().parents[2]))
        import subprocess
        sysroot = Path(subprocess.check_output(
            [os.environ.get("FORMAL_RUSTC_BIN", "rustc"), "--print", "sysroot"], text=True
        ).strip())
        name = audit_symbol("6shared5pivot11median3_rec")
        graph = f"CALL\t{name}\t{name}\n"
        read_bytes = Path.read_bytes
        for relative in ("crates/shared/src/audit_record.rs",
                         "crates/shared/src/audit_checkpoint.rs",
                         "crates/system-services/src/bin/audit.rs"):
            def changed(path):
                data = read_bytes(path)
                return data + b"// drift\n" if path == repo / relative else data
            with patch.object(Path, "read_bytes", changed):
                with self.assertRaisesRegex(ValueError, "Audit sort proof input changed"):
                    bounds.checked_bounds(graph, sysroot, repo)

    def test_audit_alias_module_and_capacity_context_drift_refuse_bounds(self):
        repo = Path(os.environ.get("FORMAL_SOURCE_ROOT", Path(__file__).resolve().parents[2]))
        import subprocess
        sysroot = Path(subprocess.check_output(
            [os.environ.get("FORMAL_RUSTC_BIN", "rustc"), "--print", "sysroot"], text=True
        ).strip())
        name = audit_symbol("8unstable9quicksort9quicksort")
        graph = f"CALL\t{name}\t{name}\n"
        read_bytes = Path.read_bytes
        for relative, before, after in (
            ("crates/system-services/src/audit_persistence.rs",
             b"use shared::audit_checkpoint::{self,", b"use wrapper::audit_checkpoint::{self,"),
            ("crates/shared/src/lib.rs", b"pub mod audit_checkpoint;",
             b'#[path = "other_checkpoint.rs"]\npub mod audit_checkpoint;'),
            ("crates/shared/src/system_boot.rs", b"pub const AUDIT_SPOOL_RECORD_CAPACITY:",
             b"#[cfg(feature = \"other\")]\npub const AUDIT_SPOOL_RECORD_CAPACITY:"),
            ("crates/system-services/Cargo.toml", b"shared =", b"other_shared ="),
        ):
            def changed(path):
                data = read_bytes(path)
                if path == repo / relative:
                    self.assertIn(before, data)
                    return data.replace(before, after)
                return data
            with patch.object(Path, "read_bytes", changed):
                with self.assertRaisesRegex(ValueError, "(?:Native|Audit) sort proof input changed"):
                    bounds.checked_bounds(graph, sysroot, repo)


if __name__ == "__main__":
    unittest.main()
