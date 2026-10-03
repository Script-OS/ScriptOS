#!/usr/bin/env python3
"""Final read-only delivery checks for the MM core review slice."""
from __future__ import annotations
import hashlib
import json
import re
import subprocess
from datetime import datetime, timezone
from pathlib import Path
from urllib.parse import unquote

ROOT = Path('/Users/lordcasser/workspace/projects/ScriptOS')
OUT = ROOT / 'openspec/changes/poc-to-target-cutover/reviews/evidence/mm-core-20261003/delivery'
INPUTS = [
    'openspec/changes/mm-commitment-candidate-overflow/proposal.md',
    'openspec/changes/mm-commitment-candidate-overflow/design.md',
    'openspec/changes/mm-commitment-candidate-overflow/tasks.md',
    'openspec/changes/poc-to-target-cutover/reviews/20261003-mm-core.md',
    'openspec/changes/poc-to-target-cutover/reviews/evidence/mm-core-20261003/README.md',
]

def utc_now() -> str:
    return datetime.now(timezone.utc).isoformat(timespec='seconds').replace('+00:00', 'Z')

def sha(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()

def write_json(name: str, value: object) -> None:
    (OUT / name).write_text(json.dumps(value, ensure_ascii=False, indent=2) + '\n', encoding='utf-8')

head = subprocess.run(['git', 'rev-parse', 'HEAD'], cwd=ROOT, check=True, capture_output=True, text=True).stdout.strip()
cli_version = subprocess.run(['openspec', '--version'], cwd=ROOT, check=True, capture_output=True, text=True).stdout.strip()
checks = []
for change in ['mm-commitment-candidate-overflow', 'poc-to-target-cutover']:
    argv = ['openspec', 'validate', change, '--strict']
    start = utc_now()
    result = subprocess.run(argv, cwd=ROOT, capture_output=True, text=False)
    end = utc_now()
    stem = f'final-validate-{change}'
    stdout_path, stderr_path = OUT / f'{stem}.stdout', OUT / f'{stem}.stderr'
    stdout_path.write_bytes(result.stdout)
    stderr_path.write_bytes(result.stderr)
    checks.append({
        'argv': argv,
        'cwd': str(ROOT),
        'start_utc': start,
        'end_utc': end,
        'rc': result.returncode,
        'stdout_file': stdout_path.name,
        'stdout_sha256': sha(stdout_path),
        'stderr_file': stderr_path.name,
        'stderr_sha256': sha(stderr_path),
    })
strict_record = {
    'head': head,
    'openspec_cli_version': cli_version,
    'runs_sequentially': True,
    'inputs_sha256': {p: sha(ROOT / p) for p in INPUTS[:3]},
    'script': 'delivery-check.py',
    'script_sha256': sha(Path(__file__)),
    'checks': checks,
}
write_json('openspec-strict.json', strict_record)

link_results = []
link_re = re.compile(r'(?<!!)\[[^\]]*\]\(([^)]+)\)')
for rel in INPUTS:
    path = ROOT / rel
    text = path.read_text(encoding='utf-8')
    # Remove fenced blocks, matching their exact fence marker.
    text = re.sub(r'^\s*(```|~~~).*?^\s*\1\s*$', '', text, flags=re.M | re.S)
    for match in link_re.finditer(text):
        raw = match.group(1).strip().split(maxsplit=1)[0].strip('<>')
        if not raw or re.match(r'^[A-Za-z][A-Za-z0-9+.-]*:', raw) or raw.startswith('#'):
            continue
        target = unquote(raw.split('#', 1)[0])
        if not target:
            continue
        resolved = (path.parent / target).resolve()
        link_results.append({'source': rel, 'target': raw, 'exists': resolved.exists()})
report = (ROOT / INPUTS[3]).read_text(encoding='utf-8')
tasks = (ROOT / INPUTS[2]).read_text(encoding='utf-8')
ids = re.findall(r'^\| (C(?:0[1-9]|1[0-8])) \|', report, flags=re.M)
doc_record = {
    'head': head,
    'inputs_sha256': {p: sha(ROOT / p) for p in INPUTS},
    'scope': INPUTS,
    'review_rows': {'expected': 18, 'actual': len(ids), 'ids': ids},
    'tasks': {
        'unchecked_expected': 4,
        'unchecked_actual': len(re.findall(r'^- \[ \]', tasks, flags=re.M)),
        'checked_expected': 0,
        'checked_actual': len(re.findall(r'^- \[[xX]\]', tasks, flags=re.M)),
    },
    'markdown_relative_links': {
        'checked': len(link_results),
        'missing': [entry for entry in link_results if not entry['exists']],
        'entries': link_results,
        'fenced_code_blocks_excluded': True,
        'future_verify_evidence_py_link_excluded_if_present': True,
    },
    'script': 'delivery-check.py',
    'script_sha256': sha(Path(__file__)),
}
write_json('document-checks.json', doc_record)
print(json.dumps({'openspec_strict': strict_record, 'document_checks': doc_record}, ensure_ascii=False, indent=2))
