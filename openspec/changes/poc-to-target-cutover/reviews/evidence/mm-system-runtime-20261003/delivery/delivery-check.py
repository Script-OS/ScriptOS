#!/usr/bin/env python3
"""Scoped read-only OpenSpec and Markdown-link delivery checks."""
from __future__ import annotations
import hashlib
import json
import re
import subprocess
from datetime import datetime, timezone
from pathlib import Path
from urllib.parse import unquote

ROOT = Path('/Users/lordcasser/workspace/projects/ScriptOS')
OUT = ROOT / 'openspec/changes/poc-to-target-cutover/reviews/evidence/mm-system-runtime-20261003/delivery'
INPUTS = [
    'openspec/changes/poc-to-target-cutover/reviews/20261003-mm-system-runtime.md',
    'openspec/changes/bulk-profile-single-publication/proposal.md',
    'openspec/changes/bulk-profile-single-publication/design.md',
    'openspec/changes/bulk-profile-single-publication/tasks.md',
    'openspec/changes/poc-to-target-cutover/reviews/evidence/mm-system-runtime-20261003/README.md',
]

def utc_now() -> str:
    return datetime.now(timezone.utc).isoformat(timespec='seconds').replace('+00:00', 'Z')

def sha(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()

def write_json(name: str, value: object) -> None:
    (OUT / name).write_text(json.dumps(value, ensure_ascii=False, indent=2) + '\n', encoding='utf-8')

head = subprocess.run(['git', 'rev-parse', 'HEAD'], cwd=ROOT, check=True, capture_output=True, text=True).stdout.strip()
cli_version = subprocess.run(['openspec', '--version'], cwd=ROOT, check=True, capture_output=True, text=True).stdout.strip()
validation_runs = []
for change in ['bulk-profile-single-publication', 'poc-to-target-cutover']:
    argv = ['openspec', 'validate', change, '--strict']
    start = utc_now()
    result = subprocess.run(argv, cwd=ROOT, capture_output=True, text=False)
    end = utc_now()
    stem = f'validate-{change}'
    stdout_path, stderr_path = OUT / f'{stem}.stdout', OUT / f'{stem}.stderr'
    stdout_path.write_bytes(result.stdout)
    stderr_path.write_bytes(result.stderr)
    validation_runs.append({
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
    'commands_run_sequentially': True,
    'validated_changes': ['bulk-profile-single-publication', 'poc-to-target-cutover'],
    'input_sha256': {p: sha(ROOT / p) for p in INPUTS[1:4]},
    'script': 'delivery-check.py',
    'script_sha256': sha(Path(__file__)),
    'runs': validation_runs,
}
write_json('openspec-strict.json', strict_record)

# Only Markdown links outside fenced code blocks are considered. README's cleanup/archive/verifier
# filenames are inline code references, intentionally not treated as links.
link_pattern = re.compile(r'(?<!!)\[[^\]]*\]\(([^)]+)\)')
links = []
for rel in INPUTS:
    path = ROOT / rel
    body = path.read_text(encoding='utf-8')
    body = re.sub(r'^\s*(```|~~~).*?^\s*\1\s*$', '', body, flags=re.M | re.S)
    for match in link_pattern.finditer(body):
        raw = match.group(1).strip().split(maxsplit=1)[0].strip('<>')
        if not raw or re.match(r'^[A-Za-z][A-Za-z0-9+.-]*:', raw) or raw.startswith('#'):
            continue
        target = unquote(raw.split('#', 1)[0])
        if not target:
            continue
        resolved = (path.parent / target).resolve()
        links.append({'source': rel, 'target': raw, 'exists': resolved.exists()})
report = (ROOT / INPUTS[0]).read_text(encoding='utf-8')
tasks = (ROOT / INPUTS[3]).read_text(encoding='utf-8')
row_ids = re.findall(r'^\| (R(?:0[1-9]|1[0-8])) \|', report, flags=re.M)
document_record = {
    'head': head,
    'input_sha256': {p: sha(ROOT / p) for p in INPUTS},
    'scope': INPUTS,
    'report_rows': {'expected': 18, 'actual': len(row_ids), 'ids': row_ids},
    'tasks': {
        'unchecked_expected': 4,
        'unchecked_actual': len(re.findall(r'^- \[ \]', tasks, flags=re.M)),
        'checked_expected': 0,
        'checked_actual': len(re.findall(r'^- \[[xX]\]', tasks, flags=re.M)),
    },
    'relative_markdown_links': {
        'checked': len(links),
        'missing': [link for link in links if not link['exists']],
        'entries': links,
        'fenced_code_blocks_excluded': True,
        'cleanup_archive_verifier_code_paths_are_not_markdown_links': True,
    },
    'script': 'delivery-check.py',
    'script_sha256': sha(Path(__file__)),
}
write_json('document-checks.json', document_record)
print(json.dumps({'openspec_strict': strict_record, 'document_checks': document_record}, ensure_ascii=False, indent=2))
