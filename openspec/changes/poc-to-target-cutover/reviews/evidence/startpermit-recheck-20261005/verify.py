#!/usr/bin/env python3
"""Read-only StartPermit evidence QA. Parses JSON/logs; never executes archive members."""
import argparse, hashlib, json, pathlib, re, sys, tarfile
FILE=pathlib.Path(__file__).resolve()
if (FILE.parent/'manifest.json').is_file():
    ROOT=FILE.parents[6]; DEFAULT_E=FILE.parent
else:
    ROOT=FILE.parents[4]
    DEFAULT_E=ROOT/'openspec/changes/poc-to-target-cutover/reviews/evidence/startpermit-recheck-20261005'
def sha(b): return hashlib.sha256(b).hexdigest()
def require(ok,msg):
    if not ok: raise AssertionError(msg)
def readj(tf,name): return json.load(tf.extractfile(name))
def main():
    ap=argparse.ArgumentParser()
    ap.add_argument('--evidence-dir',type=pathlib.Path,default=DEFAULT_E)
    ap.add_argument('--current',action='store_true',help='also verify owned report and published navigation')
    args=ap.parse_args(); E=args.evidence_dir.resolve(); current=args.current
    mf=json.loads((E/'manifest.json').read_text())
    members=mf['members']; archive=E/'bundle.tar.gz'; raw=archive.read_bytes()
    require(len(raw)==mf['archive']['bytes'] and sha(raw)==mf['archive']['sha256'],'bundle.tar.gz size/SHA mismatch')
    with tarfile.open(archive,'r:gz') as tf:
        tarrows=tf.getmembers(); tar_names=[m.name for m in tarrows]
        require(len(tar_names)==len(set(tar_names))==len(members)==len({r['name'] for r in members}),'duplicate archive/manifest members')
        require(all(not n.startswith('/') and '..' not in pathlib.PurePosixPath(n).parts for n in tar_names),'unsafe archive paths')
        require(set(tar_names)=={r['name'] for r in members},'manifest/tar member set mismatch')
        for r in members:
            b=tf.extractfile(r['name']).read()
            require(len(b)==r['bytes'] and sha(b)==r['sha256'],f"tar member mismatch: {r['name']}")
        # Inputs: 554 source files from the baseline plus one explicit target spec.
        source=readj(tf,'host/source.json'); extra=readj(tf,'formal/additional-inputs.json')
        require(len(source['files'])==554 and source['source_count']==554,'source index count mismatch')
        require(len(extra['files'])==1,'additional input count mismatch')
        require(source['baseline']==mf['baseline'] and extra['baseline']==mf['baseline'],'input baseline mismatch')
        input_rows=[('baseline/'+r['path'],r) for r in source['files']]+[('additional-inputs/'+r['path'],r) for r in extra['files']]
        require(len(input_rows)==len({r['path'] for _,r in input_rows})==555,'repository input count mismatch')
        for p,r in input_rows:
            b=tf.extractfile(p).read(); require(len(b)==r['bytes'] and sha(b)==r['sha256'],f'input mismatch: {p}')
        inv=readj(tf,'inventory/inventory.json'); invrows=inv['inputs']
        require(len(invrows)==38,'inventory snapshot row count mismatch')
        invkeys={(r['snapshot'],r['path']) for r in invrows}
        duplicate_keys=sorted(k for k in invkeys if sum((x['snapshot'],x['path'])==k for x in invrows)>1)
        expected_duplicates=[('baseline','crates/boot/formal-call-depth.awk'),('baseline','crates/boot/formal-call-graph.awk'),('baseline','crates/boot/formal-native-sort-bounds.py')]
        require(len(invkeys)==35 and duplicate_keys==expected_duplicates,'inventory duplicate key set differs from the reconciled 38-record/35-snapshot schema')
        for key in duplicate_keys:
            group=[x for x in invrows if (x['snapshot'],x['path'])==key]
            require(len(group)==2 and group[0]==group[1],f'inventory duplicate rows not identical: {key}')
        for r in invrows:
            b=tf.extractfile('inventory/'+r['file']).read()
            require(len(b)==r['bytes'] and sha(b)==r['sha256'],f"inventory snapshot mismatch: {r['snapshot']} {r['path']}")
        recipe=readj(tf,'inventory/formal-recipe.json'); rr=recipe['frozen_inputs']
        require(len(rr)==10 and recipe['baseline_commit']=='70e4b739607633c94611044f42e9004ee2622db3','formal recipe snapshot count/baseline mismatch')
        baseby={r['path']:r for r in source['files']}
        baseby.update({r['path']:r for r in extra['files']})
        for r in rr:
            b=tf.extractfile('inventory/'+r['frozen_copy']).read()
            require(len(b)==r['bytes'] and sha(b)==r['sha256'],f"70e4 recipe snapshot mismatch: {r['path']}")
            peer=baseby.get(r['path']); require(peer is not None and peer['bytes']==r['bytes'] and peer['sha256']==r['sha256'],f"70e snapshot differs from 9b baseline: {r['path']}")
        # Host commands and actual test output. The original audit's last run recorded
        # 1113 parsed passes; optional should-panic syntax restores the 3 omitted names.
        hcmd=readj(tf,'host/commands.json'); scope=readj(tf,'host/scope.json'); rec=readj(tf,'host/reconciled-tests.json')
        require(len(hcmd)==4 and all(c['returncode']==0 for c in hcmd),'host product command RC mismatch')
        require(scope['test_executions']==1271 and scope['unique_tests']==1116 and scope['default_lifecycle']==155 and scope['c4_full_kernel']==1116,'host scope counts mismatch')
        require(rec['test_executions']==1271 and rec['unique_tests']==1116 and rec['parser']==r'^test (\S+)(?: - should panic)? \.\.\. ok$','reconciled metadata mismatch')
        pattern=re.compile(r'^test (\S+?)(?: - should panic)? \.\.\. ok$',re.M)
        executed=[]; omissions=[]
        for run in rec['runs']:
            require(run['returncode']==0,'reconciled test command failed')
            name=run['name']; log=tf.extractfile('host/'+name+'.stdout').read().decode()
            names=pattern.findall(log)
            require(f"{run['expected_passed']} passed; 0 failed;" in log and 'test result: ok.' in log,f'libtest summary failed: {name}')
            require(names==run['passed_tests'],f"should-panic reparse differs from reconciliation: {name}")
            require(len(names)==run['expected_passed'],f"test count mismatch: {name}")
            executed.extend(names); omissions.extend(run.get('old_parser_omitted_should_panic_names',[]))
        require(len(executed)==1271 and len(set(executed))==1116,'reparsed test census mismatch')
        errors=readj(tf,'host/audit-helper-errors.json'); missed=errors['runner']['observed_omissions']
        require(len(missed)==3 and set(missed)==set(omissions) and set(missed).issubset(set(executed)),'old should-panic omission list mismatch')
        last=[c for c in hcmd if c['name']=='04-c4-full-kernel'][0]
        require(len(last['passed_tests'])==1113 and set(last['passed_tests'])==set(executed)-set(missed),'original 1113-name list was not preserved')
        # Formal build and 23 tool/check commands, including exactly two intended rejects.
        build=readj(tf,'formal/build.json'); checks=readj(tf,'formal/checks.json'); elf=readj(tf,'formal/elf.json')
        fcmd=readj(tf,'formal/checks-commands.json')
        require(build['returncode']==0 and build['baseline']==mf['baseline'] and not build['full_formal_gate'],'formal build metadata mismatch')
        require(len(fcmd)==23,'formal command count mismatch')
        rejects={'fixture-depth-cycles','fixture-depth-unknown'}
        observed={c['name'] for c in fcmd if c['returncode']==1}
        require(observed==rejects and all(c['returncode']==c['expected_returncode'] for c in fcmd),'formal expected reject set/RC mismatch')
        require(checks['s1_root_count']==51 and checks['s1_all_passed'] is True and checks['bootstrap_call_depth_bytes']==63200 and checks['bootstrap_limit_bytes']==65536 and checks['entry_prefix_gate'],'formal root/bootstrap metrics mismatch')
        boot=tf.extractfile('formal/bootstrap-depth.stdout').read().decode().splitlines()[0].split()
        require(boot==['OK','_start','63200'],'bootstrap raw depth mismatch')
        s1=[line.split() for line in tf.extractfile('formal/s1-depth.stdout').read().decode().splitlines()]
        require(len(s1)==51 and all(len(r)==3 and r[0]=='OK' and int(r[2])<=507904 for r in s1),'raw 51-root result mismatch')
        require([r[1] for r in s1]==recipe['call_graph_and_depth']['s1_roots'],'raw S1 roots differ from recipe')
        require(max(s1,key=lambda r:int(r[2]))==['OK','formal_progress_generation_exit_rust','425232'],'raw S1 maximum mismatch')
        require(len(checks['checker_fixtures'])==6,'checker fixture count mismatch')
        eb=tf.extractfile('formal/kernel.elf').read(); require(len(eb)==elf['bytes'] and sha(eb)==elf['sha256']==checks['elf_sha256'],'formal ELF artifact mismatch')
        arts={a['path']:a for a in checks['packaging']['artifacts']}
        for p in ('kernel.plan','kernel.image'):
            b=tf.extractfile('formal/'+p).read(); a=arts[p]
            require(len(b)==a['bytes'] and sha(b)==a['sha256'],f'packaging artifact mismatch: {p}')
        require([arts[p]['bytes'] for p in ('kernel.plan','kernel.image')]==[448,26763264],'packaging size mismatch')
        strict=readj(tf,'validation/strict-summary.json')
        require(len(strict)==2 and all(x['returncode']==0 for x in strict),'strict validation receipts mismatch')
        report_status='not checked'
        if current:
            pub=json.loads((E/'publication.json').read_text())
            for path,row in pub['owned_documents'].items():
                p=ROOT/path; require(p.is_file() and sha(p.read_bytes())==row['sha256'],f'owned report hash mismatch: {path}')
            for path,nav in pub['navigation'].items():
                text=(ROOT/path).read_text()
                for rep in nav.get('replacements',[]): require(text.count(rep['new'])==1,f"navigation replacement mismatch: {path}")
                for ins in nav.get('insertions',[]): require(text.count(ins['text'])==1,f"navigation insertion mismatch: {path}")
            report_status='owned report and navigation match publication.json'
        print(json.dumps({'success':True,'manifest_members':len(members),'tar_members':len(tar_names),'repo_inputs':555,'inventory_records':38,'inventory_distinct_snapshots':len(invkeys),'duplicate_inventory_keys':duplicate_keys,'formal_recipe_snapshots':10,'host_commands':4,'original_parser_tests':1113,'omitted_should_panic_names':missed,'reparsed_executions':1271,'unique_tests':1116,'formal_commands':23,'expected_rejects':sorted(rejects),'formal_s1_roots':51,'bootstrap_call_depth_bytes':63200,'strict':len(strict),'current_publication':report_status},ensure_ascii=False))
if __name__=='__main__':
    try: main()
    except Exception as e:
        print(json.dumps({'success':False,'error':str(e)},ensure_ascii=False),file=sys.stderr); raise
