from pathlib import Path
import hashlib,json
E=Path('/Users/lordcasser/workspace/scriptos-evidence/audit-durable-20261008-v1')
script=E/'runners/package-query-native-capacity-archive-root-v1.py'
source=script.read_text()
assert hashlib.sha256(source.encode()).hexdigest()=='6632d0ddc20b6aec1bd8619203c4a94c0adba2437b211248426e1f5f31a6c226'
# Reconstruct the fixed v1 inventory without running its tar-writing section.
# The already completed, immutable gzip is retained; this reader only splits it.
prefix=source.split("archive=O/(stem+'.tar.gz.part-001')",1)[0]
assert len(prefix)<len(source)
prefix=prefix.replace("O=E/'package-query-native-capacity-archive-root-v1'", "O=E/'package-query-native-capacity-archive-root-v2'")
namespace={};exec(compile(prefix,str(script)+'#inventory-only','exec'),namespace)
O=namespace['O'];R=namespace['R'];fact=namespace['fact'];key=namespace['key'];load=namespace['load']
full=E/'package-query-native-capacity-archive-root-v1/20261010-query-native-capacity.tar.gz.part-001'
assert fact(full)['bytes']==68545416 and fact(full)['sha256']=='223891d74dc6c48698b19cd521bd1dc64a43c70f35c16bb6f78b3ab7b37a5bbd'
validation=namespace['validate_tar'](full,namespace['members'])
parts=[];h=hashlib.sha256()
with full.open('rb') as f:
 while b:=f.read(41943040):
  p=O/('20261010-query-native-capacity.tar.gz.part-'+str(len(parts)+1).zfill(3))
  with p.open('xb') as out:out.write(b)
  p.chmod(0o644);h.update(p.read_bytes())
  assert p.stat().st_size<=41943040
  parts.append({'path':'openspec/changes/package-query-memory-lifecycle/evidence/'+p.name,**fact(p)})
assert len(parts)==2 and h.hexdigest()==fact(full)['sha256']
assert all(fact(p)==v for p,v in namespace['source_facts'].items())
adoption=namespace['adoption'];old=namespace['old'];old_manifest=namespace['old_manifest']
manifest={'schema':'package-query-native-capacity-v1','status':'PASS',
 'scope':'memory2.2a positive capacity/ownerBuffer/terminalClose/same-provider followup only; not full2.2, unknown/cancel, ordinary Assembly/Start or fullM1',
 'source_count':636,'actual_host':{'session_id':97443,'terminal_chunk_id':'ac24c1','returncode':0,'passed':355,'failed':0,'ignored':0},
 'actual_producer':{'session_id':52931,'terminal_chunk_id':'9f0baf','returncode':0,'calls':20,'artifacts':17},
 'actual_guest':{'session_id':66555,'terminal_chunk_id':'a9556f','returncode':0,'elapsed_seconds':631.467480417},
 'archive':{'parts':parts,'compressed_bytes':fact(full)['bytes'],'concatenated_sha256':fact(full)['sha256'],
  'member_count':len(namespace['members']),'logical_payload_count':len(namespace['payloads']),'max_part_bytes':41943040,'validation':validation,'part_concat_full_sha_verified':True},
 'members':namespace['members'],'payloads':namespace['payloads'],'references':namespace['references'],'excluded_payloads':namespace['excluded'],
 'prior_archive':{'manifest_path':str(old_manifest.relative_to(R)),**fact(old_manifest),'parts':old['archive']['parts'],'validation':namespace['prior_validation']},
 'raw_disk_payload_included':False,'dependency_count':len(adoption['retained_actual_host_dependencies']),'proof_input_bindings':namespace['proof_bindings'],
 'cleanup':adoption['cleanup'],'root_terminal_receipt':fact(E/'package-query-native-capacity-terminal-readback-root-v1/receipt.json'),
 'root_wire_receipt':fact(E/'package-query-native-capacity-wire-readback-root-v1/receipt.json'),
 'archive_part_limit_history':{'v1_actual_failure':load(full.parent/'actual-failure.json'),'limit_preserved':True},
 'split_reader':{'path':str(Path(__file__)),**fact(Path(__file__))},'inventory_reader':{'path':str(script),**fact(script)}}
(O/'20261010-query-native-capacity-manifest.json').write_text(json.dumps(manifest,indent=2)+'\n')
print(json.dumps({'status':'PASS','parts':parts,'members':len(namespace['members']),'logical_payloads':len(namespace['payloads']),
 'references':len(namespace['references']),'external_raw_count':len(namespace['excluded']),'manifest':fact(O/'20261010-query-native-capacity-manifest.json')}))
