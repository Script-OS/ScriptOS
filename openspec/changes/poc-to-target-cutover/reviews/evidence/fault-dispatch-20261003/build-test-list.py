from pathlib import Path
import re
OUT=Path('target/os-review-20261003/fault-dispatch-checks/exact-tests.txt')
def tests(path, lo=1, hi=None):
    lines=Path(path).read_text().splitlines(); end=min(hi or len(lines),len(lines)); out=[]
    for i in range(lo-1,end):
        if re.match(r'\s*#\[test\]',lines[i]):
            for j in range(i+1,min(i+10,end)):
                m=re.search(r'\bfn\s+([A-Za-z_]\w*)\s*\(',lines[j])
                if m: out.append((j+1,m.group(1))); break
    return lines,out
fault_path='crates/sos-kernel/src/fault.rs'
fl,main=tests(fault_path,17454,18874)
assert len(main)==32,len(main)
special=[]
for line in [12941,13450,13525,13713]:
    _,t=tests(fault_path,line-1,line+1)
    assert len(t)==1 and t[0][0]==line,(line,t)
    special.append(t[0])
_,ipc=tests('crates/sos-kernel/src/fault_ipc_tests.rs')
assert len(ipc)==5,ipc
formal_path='crates/sos-kernel/src/formal_runtime.rs'
formal_name='fault_block_preserves_exact_pc_and_has_no_wait_id_then_resumes_exact_context'
formal_lines=Path(formal_path).read_text().splitlines()
formal=[(i+1,formal_name) for i,l in enumerate(formal_lines) if re.search(r'\bfn\s+'+formal_name+r'\s*\(',l)]
assert len(formal)==1
# line 3492 calls the real reply helper inside this fixture helper; this test calls that helper with install=true.
mem_path='crates/sos-kernel/src/memory_control_anonymous_tests.rs'
mem_lines=Path(mem_path).read_text().splitlines()
assert 'life.reply_anonymous_fault_install(' in mem_lines[3491]
mem_name='live_decommit_unknown_keeps_closed_sources_and_refunds_only_mapped_pages'
mem=[(i+1,mem_name) for i,l in enumerate(mem_lines) if re.search(r'\bfn\s+'+mem_name+r'\s*\(',l)]
assert len(mem)==1 and 3387 < mem[0][0] < 3550,mem
# Explicit lifecycle anonymous closed-loop regression observation.
la_path='crates/sos-kernel/src/lifecycle_anonymous_tests.rs'
la_name='anonymous_fault_reply_installs_retained_leaf_and_keeps_backing_on_failed_attempt'
la_lines=Path(la_path).read_text().splitlines()
la=[(i+1,la_name) for i,l in enumerate(la_lines) if re.search(r'\bfn\s+'+la_name+r'\s*\(',l)]
assert len(la)==1 and la[0][0]==1149
# BootFault key lifecycle fixtures.
bg_path='crates/sos-kernel/src/boot_generation_ledger.rs'
bg_lines=Path(bg_path).read_text().splitlines()
bg_names=['install_boot_fault_reply_key_is_one_shot_and_requires_canonical_entropy_root','install_boot_fault_reply_key_rejects_bad_reads_without_poisoning_retry']
bg=[]
for name in bg_names:
    hits=[(i+1,name) for i,l in enumerate(bg_lines) if re.search(r'\bfn\s+'+name+r'\s*\(',l)]
    assert len(hits)==1,hits; bg += hits
rows=[]
for line,name in main: rows.append((f'fault::tests::{name}',f'{fault_path}:{line}'))
for line,name in special: rows.append((f'fault::tests::{name}',f'{fault_path}:{line} [explicit line]'))
for line,name in ipc: rows.append((f'fault::fault_ipc_tests::{name}',f'crates/sos-kernel/src/fault_ipc_tests.rs:{line}'))
rows.append((f'formal_runtime::tests::formal_fault_tests::{formal_name}',f'{formal_path}:{formal[0][0]}'))
rows.append((f'memory_control::anonymous::tests::{mem_name}',f'{mem_path}:3514 [test calls helper at 3492 with install=true]'))
rows.append((f'lifecycle::anonymous::tests::{la_name}',f'{la_path}:{la[0][0]}'))
for line,name in bg: rows.append((f'boot_generation_ledger::tests::{name}',f'{bg_path}:{line}'))
assert len(rows)==46,len(rows)
assert len(set(n for n,_ in rows))==len(rows)
OUT.write_text(f'count={len(rows)}\nmain_fault_range={len(main)} special_fault={len(special)} fault_ipc={len(ipc)} formal={len(formal)} memory_control={len(mem)} lifecycle_anonymous={len(la)} boot_key={len(bg)}\n'+'\n'.join(f'{n}\t{where}' for n,where in rows)+'\n')
print(OUT.read_text(),end='')
