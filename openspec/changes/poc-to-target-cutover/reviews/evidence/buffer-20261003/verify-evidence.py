from pathlib import Path
import hashlib, json, subprocess
HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[5]
manifest = json.loads((HERE / 'manifest.json').read_text())
def check(path, entry):
    data = path.read_bytes()
    assert len(data) == entry['size'] and hashlib.sha256(data).hexdigest() == entry['sha256'], str(path)
for entry in manifest['evidence_files']:
    check(HERE / entry['path'], entry)
for entry in manifest['unchanged_inputs']:
    check(ROOT / entry['path'], entry)
subprocess.run(['git', 'apply', '--check', str(HERE / 'audit-test.patch')], cwd=ROOT, check=True)
print(json.dumps({'evidence_files':len(manifest['evidence_files']), 'unchanged_inputs':len(manifest['unchanged_inputs']), 'attempts':len(manifest['attempts']), 'patch_applies_to_unchanged_main_source':True}))
