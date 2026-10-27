#!/usr/bin/env python3
"""Tests for the closed HS stack proof's ELF and call-depth witnesses."""

import argparse
import importlib.util
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

sys.dont_write_bytecode = True


SCRIPT_DIR = Path(__file__).resolve().parent
HELPER_PATH = SCRIPT_DIR / "verify-formal-hs-stack.py"
DEPTH_AWK = SCRIPT_DIR / "formal-call-depth.awk"


def load_helper():
    spec = importlib.util.spec_from_file_location("verify_formal_hs_stack", HELPER_PATH)
    if spec is None or spec.loader is None:
        raise RuntimeError(f"cannot load {HELPER_PATH}")
    helper = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(helper)
    return helper


HELPER = load_helper()


class HashDomainTests(unittest.TestCase):
    def setUp(self):
        shared = SCRIPT_DIR.parent / "shared/src"
        self.bundle = (shared / "boot_bundle.rs").read_text()
        self.m1 = (shared / "m1_boot_source.rs").read_text()

    def test_whole_parent_needs_one_more_conservative_frame_than_one_bundle(self):
        self.assertEqual(HELPER.hs_hash_recursion_bound(self.bundle, self.m1), 18)
        self.assertEqual((64 * 1024 * 1024 // 1024).bit_length(), 17)

    def test_capacity_or_padding_drift_requires_a_new_domain_proof(self):
        for bundle, m1 in (
            (self.bundle.replace("64 * 1024 * 1024;", "128 * 1024 * 1024;"), self.m1),
            (self.bundle, self.m1.replace("HEADER_BLOCK_BYTES: usize = 4096;", "HEADER_BLOCK_BYTES: usize = 8192;")),
            (self.bundle, self.m1.replace("(MAX_BOOT_BUNDLE_BYTES as u64) * 2 +", "(MAX_BOOT_BUNDLE_BYTES as u64) * 3 +")),
        ):
            with self.subTest(bundle_changed=bundle != self.bundle, m1_changed=m1 != self.m1):
                with self.assertRaises(ValueError):
                    HELPER.hs_hash_recursion_bound(bundle, m1)


def parse_fixture(readelf, objdump, elf):
    symbols_text = subprocess.check_output([readelf, "-sW", str(elf)], text=True)
    disassembly = subprocess.check_output(
        [
            objdump,
            "-d",
            "--no-show-raw-insn",
            "--no-print-imm-hex",
            "-M",
            "no-aliases",
            str(elf),
        ],
        text=True,
    )
    return HELPER.read_symbols(symbols_text), HELPER.read_instructions(disassembly)


class ElfContractTests(unittest.TestCase):
    readelf = None
    objdump = None
    elf = None

    @classmethod
    def setUpClass(cls):
        cls.symbols, cls.instructions = parse_fixture(cls.readelf, cls.objdump, cls.elf)
        cls.expected = (SCRIPT_DIR / "formal-hs-stack-assembly.txt").read_text()
        cls.baseline = HELPER.assembly_contract(cls.symbols, cls.instructions)

    def assert_mutation_rejected(self, instructions):
        """The verifier rejects a contract mutation by failing its exact comparison."""
        mutated = HELPER.assembly_contract(self.symbols, instructions)
        self.assertNotEqual(mutated, self.expected)

    def function_pcs(self, name):
        start, size, _ = self.symbols[name]
        return [
            pc
            for pc in sorted(self.instructions)
            if start <= pc < start + size
        ]

    def test_canonical_elf_matches_exact_contract(self):
        self.assertEqual(self.baseline, self.expected)

    def test_terminal_entry_saves_full_hs_stack_for_independent_guest_traps(self):
        entry = self.baseline.split("[_enter_formal_boot_kernel]\n", 1)[1].split("\n[", 1)[0]
        self.assertIn("address t1,_stack_top\nsd t1,344(a0)", entry)
        self.assertNotIn("sd sp,344(a0)", entry)
        pcs = self.function_pcs("_enter_formal_boot_kernel")
        save = next(pc for pc in pcs if self.instructions[pc] == ("sd", "t1,344(a0)"))
        instructions = dict(self.instructions)
        instructions[save] = ("sd", "sp,344(a0)")
        self.assert_mutation_rejected(instructions)

    def test_guest_trap_metadata_is_saved_and_restored_per_frame(self):
        for csr, host_csr, offset in (("vscause", "scause", 504), ("vstval", "stval", 512)):
            for function, pair in (
                ("_boot_kernel_trap_entry", (("csrrs", f"t1,{csr},zero"), ("sd", f"t1,{offset}(t0)"))),
                ("_enter_formal_boot_kernel", (("ld", f"t1,{offset}(t0)"), ("csrrw", f"zero,{csr},t1"))),
                ("_restore_formal_boot_kernel", (("ld", f"t1,{offset}(t0)"), ("csrrw", f"zero,{csr},t1"))),
            ):
                with self.subTest(csr=csr, function=function):
                    pcs = self.function_pcs(function)
                    matches = [
                        index for index in range(len(pcs) - 1)
                        if tuple(self.instructions[pc] for pc in pcs[index:index + 2]) == pair
                    ]
                    self.assertEqual(len(matches), 1, "missing exact guest CSR/frame round trip")
                    for pc in pcs[matches[0]:matches[0] + 2]:
                        instructions = dict(self.instructions)
                        instructions[pc] = ("addi", "zero,zero,0")
                        self.assert_mutation_rejected(instructions)
                        op, operands = self.instructions[pc]
                        instructions[pc] = (op, operands.replace(csr, host_csr).replace(f"{offset}(t0)", "496(t0)"))
                        self.assert_mutation_rejected(instructions)

    def test_shared_supervisor_csrs_swap_guest_and_host_before_the_handler(self):
        for csr, other_csr, guest_offset, host_offset in (
            ("scounteren", "hcounteren", 520, 536),
            ("senvcfg", "henvcfg", 528, 544),
        ):
            positions = {}
            for label, function, pair in (
                ("host-save", "_enter_formal_boot_kernel", (("csrrs", f"t1,{csr},zero"), ("sd", f"t1,{host_offset}(a0)"))),
                ("guest-save", "_boot_kernel_trap_entry", (("csrrs", f"t1,{csr},zero"), ("sd", f"t1,{guest_offset}(t0)"))),
                ("host-restore", "_boot_kernel_trap_entry", (("ld", f"t1,{host_offset}(t0)"), ("csrrw", f"zero,{csr},t1"))),
                ("guest-restore", "_restore_formal_boot_kernel", (("ld", f"t1,{guest_offset}(t0)"), ("csrrw", f"zero,{csr},t1"))),
            ):
                with self.subTest(csr=csr, path=label):
                    pcs = self.function_pcs(function)
                    matches = [
                        index for index in range(len(pcs) - 1)
                        if tuple(self.instructions[pc] for pc in pcs[index:index + 2]) == pair
                    ]
                    self.assertEqual(len(matches), 1, "missing exact supervisor CSR/frame swap")
                    positions[label] = pcs[matches[0]]
                    for pc in pcs[matches[0]:matches[0] + 2]:
                        instructions = dict(self.instructions)
                        instructions[pc] = ("addi", "zero,zero,0")
                        self.assert_mutation_rejected(instructions)
                        op, operands = self.instructions[pc]
                        instructions[pc] = (op, operands.replace(csr, other_csr).replace(f"{guest_offset}(t0)", f"{host_offset}(t0)").replace(f"{host_offset}(a0)", f"{guest_offset}(a0)").replace(f"{host_offset}(t0)", "496(t0)"))
                        self.assert_mutation_rejected(instructions)
            if len(positions) == 4:
                trap_pcs = self.function_pcs("_boot_kernel_trap_entry")
                self.assertLess(positions["guest-save"], positions["host-restore"])
                # The original normalizer resolves AUIPC/JALR and relaxed JAL targets.
                trap_contract = self.baseline.split("[_boot_kernel_trap_entry]\n")[1].split("\n[")[0]
                handler_call = "jal ra,boot_kernel_trap_handle"
                self.assertEqual(trap_contract.count(handler_call), 1)
                self.assertLess(trap_contract.index(f"csrrw zero,{csr},t1"), trap_contract.index(handler_call))
                restore_pcs = self.function_pcs("_restore_formal_boot_kernel")
                self.assertLess(positions["guest-restore"], restore_pcs[-1])
                self.assertEqual(self.instructions[restore_pcs[-1]], ("sret", ""))

    def test_unconditional_jump_relaxation_preserves_exact_target_and_link_register(self):
        instructions = dict(self.instructions)
        pc = self.function_pcs("_formal_bootstrap_trap")[-1]
        op, operands = instructions[pc]
        self.assertIn(op, ("jal", "c.j"))
        target = operands.split(",")[-1]
        for equivalent in [("c.j", target), ("jal", f"zero,{target}")]:
            instructions[pc] = equivalent
            self.assertEqual(HELPER.assembly_contract(self.symbols, instructions), self.expected)
        instructions[pc] = ("jal", f"ra,{target}")
        self.assert_mutation_rejected(instructions)
        wrong_target = format(self.symbols["_formal_bootstrap_trap"][0], "#x")
        instructions[pc] = ("c.j", wrong_target)
        self.assert_mutation_rejected(instructions)

    def test_saved_handoff_sp_offset_is_rejected(self):
        instructions = dict(self.instructions)
        pc = next(
            pc
            for pc in self.function_pcs("_enter_formal_boot_kernel")
            if instructions[pc] == ("sd", "t1,344(a0)")
        )
        instructions[pc] = ("sd", "t1,352(a0)")
        self.assert_mutation_rejected(instructions)

    def test_trap_sp_allocation_is_rejected(self):
        instructions = dict(self.instructions)
        pc = next(
            pc
            for pc in self.function_pcs("_boot_kernel_trap_entry")
            if instructions[pc] == ("sd", "sp,16(t0)")
        )
        instructions[pc] = ("addi", "sp,sp,-16")
        self.assert_mutation_rejected(instructions)

    def test_sie_sscratch_order_is_rejected(self):
        instructions = dict(self.instructions)
        pcs = [
            pc
            for pc in self.function_pcs("_boot_kernel_trap_entry")
            if instructions[pc] in (("csrrc", "zero,sstatus,t1"), ("csrrw", "zero,sscratch,zero"))
        ]
        self.assertEqual(len(pcs), 2)
        instructions[pcs[0]], instructions[pcs[1]] = instructions[pcs[1]], instructions[pcs[0]]
        self.assert_mutation_rejected(instructions)

    def test_fixed_guest_spp_restore_is_rejected(self):
        instructions = dict(self.instructions)
        pc = next(
            pc
            for pc in self.function_pcs("_restore_formal_boot_kernel")
            if instructions[pc][0] == "ld"
            and instructions[pc][1].endswith(",480(t0)")
        )
        guest_spp_register = instructions[pc][1].split(",", 1)[0]
        instructions[pc] = ("addi", f"{guest_spp_register},zero,256")
        self.assert_mutation_rejected(instructions)

    def test_skipping_guest_origin_check_is_rejected(self):
        instructions = dict(self.instructions)
        pcs = self.function_pcs("_boot_kernel_trap_entry")
        mask_index = next(
            index for index, pc in enumerate(pcs)
            if instructions[pc] == ("andi", "t1,t1,128")
        )
        branch_pc = pcs[mask_index + 1]
        self.assertEqual(instructions[branch_pc][0], "beq")
        instructions[branch_pc] = ("addi", "zero,zero,0")
        self.assert_mutation_rejected(instructions)

    def test_branch_relocation_is_rejected_even_with_decorative_target(self):
        instructions = dict(self.instructions)
        pc = next(
            pc
            for pc in self.function_pcs("_boot_kernel_trap_entry")
            if instructions[pc][0] == "beq" and instructions[pc][1].startswith("t0,zero,")
        )
        op, operands = instructions[pc]
        fields = operands.split(",")
        fields[-1] = format(self.symbols["_restore_formal_boot_kernel"][0], "#x")
        instructions.update(HELPER.read_instructions(
            f"{pc:x}: {op} {','.join(fields)} <_formal_boot_kernel_fail> # forged comment\n"
        ))
        self.assert_mutation_rejected(instructions)



class CallDepthTests(unittest.TestCase):
    def run_depth(self, include_trap_edge):
        lines = [
            "LIMIT\t100",
            "SIZE\tenter\t80",
            "SIZE\ttrap\t30",
            "FUNC\tenter\t10\t4",
            "FUNC\ttrap\t20\t4",
        ]
        if include_trap_edge:
            lines.append("CALL\tenter\ttrap")
        lines.append("ROOT\tenter")
        with tempfile.TemporaryDirectory(prefix="formal-hs-depth-") as directory:
            fixture = Path(directory) / "depth.in"
            fixture.write_text("\n".join(lines) + "\n")
            return subprocess.run(
                ["awk", "-f", str(DEPTH_AWK), str(fixture)],
                capture_output=True,
                text=True,
                check=False,
            )

    def test_independent_trap_stack_avoids_retaining_boot_frames(self):
        with_edge = self.run_depth(True)
        self.assertNotEqual(with_edge.returncode, 0)
        self.assertIn("FAIL enter 110", with_edge.stdout)
        self.assertIn("path enter -> trap", with_edge.stdout)

        without_edge = self.run_depth(False)
        self.assertEqual(without_edge.returncode, 0)
        self.assertIn("OK enter 80", without_edge.stdout)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("elf", type=Path)
    parser.add_argument("--readelf", required=True)
    parser.add_argument("--objdump", required=True)
    args, unittest_args = parser.parse_known_args()
    ElfContractTests.readelf = args.readelf
    ElfContractTests.objdump = args.objdump
    ElfContractTests.elf = args.elf
    unittest.main(argv=[sys.argv[0], *unittest_args])


if __name__ == "__main__":
    main()
