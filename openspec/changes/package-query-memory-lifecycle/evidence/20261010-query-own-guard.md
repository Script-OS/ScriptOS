# Own query guard: finite 1.2b evidence, 2026-10-10

## Implemented boundary

Kernel ABI14 adds the mutually exclusive OWN_GUARD descriptor flag. The exact
received query Reply USE is resolved against the original caller table and sealed
provider identity during prepare and final Start admission. Guarded calls remain
Own: original charge owner/budget, depth0, a new trace, no parent or ancestry, and
no consumption of the query Reply. Reply attachment aliases are rejected before
creating the unpublished child. The original mutation lease orders cancellation
and Start publication. Cancellation wins: abort the unpublished token and restore
original custody. Start wins: cancellation does not undo already committed work.

The formal route takes one fresh machine-clock sample at the last recoverable
admission gate, requires same epoch and sample < child end <= query end, and
stores it only after all original checks pass. The commit rechecks that captured
sample under the same lease; it does not introduce a later fallible clock read.
This defines the time decision point, without claiming the hardware clock cannot
advance before the final publication instruction.

Package binds the original Reply and absolute end on its sole AnonymousMemory
stream through complete validation and temporary object Drop. Anonymous
Reserve/Release use a guarded 32-byte empty business descriptor; Commit/Decommit
retain 48 bytes and two range words. Bootstrap binding remains None. The MM
business request remains Own and the original business decoder rejects delegated.
A refused Start preserves pending/backing custody and the existing fatal path.
It is not converted to CapacityExceeded or fabricated provider failure. A closed
unknown Invocation and INVALID local handle do not prove the whole request never
started. No-effect retirement/cleanup/provider availability remain task1.2c.

## Actual verification

Final host56 froze all635 watched source files, including fixture READMEs. Five
complete affected groups returned RC0: shared460, runtime50, system-services341,
formal kernel1256 (4 ignored), packaging420 (26 ignored). Total2527 passed,
0 failed,30 ignored;39 actual Cargo test executables were retained and matched
the compiler artifacts and Running paths (217585968 bytes). Guard boundary cases
include cancellation before prepare, before final admission, and after Start;
expiry while query is still Pending; fresh epoch mismatch; consumed/stale Reply;
sealed identity mismatch; wrong flags/Send/attachment alias; abort charge reuse;
and retaining owned descriptor and earlier unknown request custody on refusal.
Host testing does not execute the Native GlobalAlloc or RV64 trap route.

Original producer30 returned RC0 with20 original calls and17 actual artifacts,
using the exact same635 source identity as host56. The mandatory Native13 static
proof passed without raising any limits. Package peak128048/effective130800
(room2752). The original kernel51, bootstrap, restore-prefix and HS gates passed;
bootstrap64272/65536, HS123552. The current restore prefix has frame0; changing
only its frame to16 in the same graph was actually rejected with RC1. Exact
fail-stop remains one self jump. These are actual RV64 compilation and static
proofs; no current guest or instruction harness was run for this item.

The proof's68 actual host dependency bindings (102276709 bytes) were retained and
fully hashed;6 payloads are new,62 match prior retained dependencies. Original
Cargo feature/backend metadata was retained before deleting only owned T30:
1599770759 bytes/2713 files. Firmware and protected original artifacts remained
unchanged. The reusable host target remains for the next authorized item.

## Original ABI14 fixture production and historical failures

Original content, closure, notes and Catalog producers regenerated complete ABI14
ELF/manifests/EntryContracts/provenance. Two content executions produced identical
14 self artifacts and2 source records. Public corpus keys, checked Catalog
binding and the independent SYSTEM Native source pin were synchronized from the
original SDK output. The existing fixture test now requires exact machine
selection equality; the producer's independent pre-ELF comparison still rejects
a mismatch. See the fixture rebuild-20261010 record for exact public identities.
No existing private bytes were read or retained by the root evidence runner; the
original signing producers consumed external keys. The disposable corpus key was
removed after production; only its public identity and removal receipt remain.

Actual unsuccessful executions remain separate: host47 compile errors;48–50
boundary-test setup failures;51 ABI known-answer vectors;52 golden/fixture/source
assertions;53 source drift; producer27 independent source-pin mismatch;28 original
nonempty-target entry rejection;29 Native-only missing RawHandle import. Final
56/30 passes do not upgrade those earlier runs. Actual logs and per-run source
snapshots retain their original outcomes. The test-only RawStore image helper
maps its existing authenticated TreeLookupNotFound to None; production lookup
bytes are unchanged. Fixture growth adjusted requested-byte measurements by408;
original allocated/committed assertions and all Native resource limits remain.

## Retained scope

The accompanying manifest/parts contain new source payloads and exact committed
archive member references for the remaining source closure. Original paths map to
complete-byte/SHA256/mode deduplicated payloads or prior committed members. RAW
images, firmware and private DER material are references or excluded, never archive
payloads. All parts are <=40MiB; one gzip/tar stream is read to EOF and every
regular member is independently hashed. Final normative/task state is also bound
by the post-seal verification sidecar.

This closes only finite atomic admission/wiring1.2b. Full1.2, cleanup1.2c,
actual Native query Buffer/terminal/rollback/provider reuse2.2, guest2.3 and full
F1/F2/M1/login/shell/ordinary application/dependency acceptance remain OPEN.

[Archive manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/package-query-memory-lifecycle/evidence/20261010-query-own-guard-manifest.json)

## Seal and independent readback

Actual Root seal RC0: one gzip stream181277126 bytes, SHA256
`05b58774d62dd2adf739a06e7f7778f59a23e627623cc6ecb516d35f2053b64b`;
five parts (4 x41943040 +13504966),965 unique regular members, expanded783810560
bytes. Root internal readback and Luna's independent zlib/tar reader verified the
complete stream, EOF/CRC, path/size/mode/fullSHA,107 source payloads+528 exact
committed references,23 external files and68 actual retained library bindings.
Every original path is preserved by exact content mappings. The legacy manifest
host_library_reference_count=68 counts bindings;6 are new payloads,62 prior.

Independent reviewer93 bound final host56 and SDK/machine pins;94 bound actual
producer30 and original Native/kernel/bootstrap/HS resource gates. Luna's complete
independent archive readback bound all965 members and exact references. Root read
their reader source and physically
rehashed all reported fixed inputs twice. The verification sidecar contains the
original reports/readers/receipts/Root physical records and exact preseal/final
normative UTF8. The seal captured task1.2b unchecked; the only task mutation after
readback is its checkbox. Manifest/parts remain immutable. Full1.2,1.2c,2.2,2.3
and guest/provider recovery remain OPEN.
