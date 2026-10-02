#!/bin/bash
set -e
cd /Users/lordcasser/workspace/projects/ScriptOS
export CARGO_TARGET_DIR=/Users/lordcasser/workspace/projects/ScriptOS/target/fault-dispatch-audit-owned-cargo
export RUST_MIN_STACK=67108864
cargo test -p sos-kernel --lib --features c4-memory-import -- --nocapture --exact \
  boot_generation_ledger::runtime_gate_tests::install_boot_fault_reply_key_is_one_shot_and_requires_canonical_entropy_root \
  boot_generation_ledger::runtime_gate_tests::install_boot_fault_reply_key_rejects_bad_reads_without_poisoning_retry
