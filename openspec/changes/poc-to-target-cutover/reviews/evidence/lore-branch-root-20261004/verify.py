#!/usr/bin/env python3
"""Read-only archive verifier; --current reports drift without executing code."""
import argparse,hashlib,json,pathlib,zipfile
E=pathlib.Path(__file__).resolve().parent;ROOT=E.parents[5]
def sha(b):return hashlib.sha256(b).hexdigest()
args=argparse.ArgumentParser();args.add_argument('--current',action='store_true');opt=args.parse_args()
m=json.loads((E/'manifest.json').read_text())
for row in m['members']:
 b=(E/row['path']).read_bytes();assert len(b)==row['bytes'] and sha(b)==row['sha256'],row['path']
groups=[('inputs.zip','input-index.json'),('corrected-inputs.zip','corrected-input-index.json'),('contract-inputs.zip','contract-input-index.json'),('final-receipts.zip','final-receipt-index.json')]
drift={};counts={}
with zipfile.ZipFile(E/'checks.zip') as checks:
 for archive,index_name in groups:
  index=json.loads(checks.read(index_name));rows=index['inputs'];counts[archive]=len(rows)
  with zipfile.ZipFile(E/archive) as z:
   assert set(z.namelist())=={r['path'] for r in rows}
   for r in rows:
    b=z.read(r['path']);assert len(b)==r['bytes'] and sha(b)==r['sha256'],(archive,r['path'])
   if opt.current:
    drift[archive]=[r['path'] for r in rows if not (ROOT/r['path']).is_file() or sha((ROOT/r['path']).read_bytes())!=r['sha256']]
 commands=[json.loads(checks.read(n)) for n in ['commands.json','corrected-commands.json','pinned-commands.json']]
 assert [len(c) for c in commands]==[5,3,6]
 for group in commands:
  for c in group:
   assert c['rc']==0 and not c['before_source_drift'] and not c['after_source_drift'],c['name']
 strict=json.loads(checks.read('strict-commands.json'));assert len(strict)==5
 assert all(c['rc']==0 and not c['before_context_drift'] and not c['after_context_drift'] for c in strict)
 assert json.loads(checks.read('strict-final-command.json'))['rc']==0
 pinned=json.loads(checks.read('pinned-observations.json'))
 assert pinned['observer_process_runs']==2 and pinned['observation_lines']==9 and pinned['original_tests']==0 and pinned['qemu_runs']==0
 assert [len(pinned['variants'][k]['observations']) for k in ['baseline','corrected']]==[4,5]
 assert all(v['package_versions_sources_checksums_all_match_frozen_project_lock'] and not v['source_drift'] for v in pinned['variants'].values())
 comparison=json.loads(checks.read('publication-comparison.json'))
 assert comparison['all_library_sources_manifest_and_original_test_bytes_equal_commit'] and comparison['store_handler_bytes_equal_commit'] and comparison['only_difference_import_whitespace']
pub=json.loads((E/'publication.json').read_text())
for path,r in pub['owned_documents'].items():assert sha((ROOT/path).read_bytes())==r['sha256'],path
for path,r in pub['navigation'].items():
 text=(ROOT/path).read_text()
 assert all(i['text'] in text for i in r['insertions']),path
 assert all(i['new'] in text and i['old'] not in text for i in r['replacements']),path
print(json.dumps({'archive_verified':True,'input_groups':counts,'recorded_successful_build_link_execution_commands':14,'strict_commands':6,'observer_process_runs_including_preliminary':4,'primary_pinned_observation_lines':9,'original_tests':0,'qemu_runs':0,'current_drift':drift if opt.current else 'not requested'},ensure_ascii=False))
