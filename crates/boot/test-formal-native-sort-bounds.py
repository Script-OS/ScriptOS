#!/usr/bin/env python3
import importlib.util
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


class SortBoundsTests(unittest.TestCase):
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


if __name__ == "__main__":
    unittest.main()
