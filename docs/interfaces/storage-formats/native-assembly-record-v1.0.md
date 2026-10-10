# Native Assembly record v1.0

This authority-free record wraps the complete Native-only, headless `SOSWSEL2` source and
its exact local Package publications. It contains no approval, launch grant, runtime ID,
NativeLoadPlan or current-trust result. `InteractiveProfile=None` retains the original
source semantics. Other Assembly dialects require a new version.

The existing workspace assembler owns the eventual AssemblyHead. Its key in that owner's
RawStore domain is BLAKE3 of `ScriptOS Assembly Head v1` followed by one NUL byte. It is
distinct from BootstrapPreparationHead. This codec does not publish either Head.

## Encoding

All integers are little-endian. The exact record length is `112 + 72 × count`, at most
4,720 bytes. Unknown versions/kinds, reserved bytes, incorrect lengths and trailing bytes
are rejected.

| Offset | Bytes | Field |
|---:|---:|---|
| 0 | 8 | magic `SOSASM01` |
| 8 | 2 | version `1` |
| 10 | 2 | header bytes `112` |
| 12 | 4 | exact total record bytes |
| 16 | 32 | nonzero original RawStore StoreId |
| 48 | 8 | nonzero stable local WorkspaceId |
| 56 | 32 | nonzero complete `SOSWSEL2` source RawObjectId |
| 88 | 8 | source bytes, `8..=262144` |
| 96 | 2 | distinct publication count, `0..=64` |
| 98 | 2 | kind `1`: Native-only/headless |
| 100 | 12 | zero |
| 112 | `72 × count` | exact Package publications |

Each publication reuses the original Package catalog's 72-byte `NodePublication` fields:
nonzero PackageRevision at offset 0, nonzero winner record RawObjectId at 32, and its
original publication Ref sequence at 64 (`1..u64::MAX-1`). Rows are strictly ordered by
PackageRevision. Repeated source forest nodes of the same revision share one publication
row; their separate node identities and bindings remain in the complete source.

The source stays a separate original RawStore Object, preserving its existing 256 KiB
ceiling. Neither source nor record uses a new hash algorithm: ObjectIds use the original
`ScriptOS RawStore Object v1\0` domain followed directly by full payload bytes. The record
ObjectId is distinct from the original source's Assembly content digest and from kernel
`AssemblyRevision`/`PackageInstanceId` local u64 names. The assembler supplies the runtime
association; hashes and forest ordinals cannot be truncated or reinterpreted as those names.

## Independent checks and retention

The restoring owner checks StoreId against its authenticated local RawStore session and
WorkspaceId against its independently authorized workspace, then reads the actual Head's
exact record and source. Their complete lengths/ObjectIds and the source owner must match.
Head Ref sequence and publication sequences must precede or equal the authenticated
committed Head boundary. A failed read or corrupt record cannot mean empty Head.

The complete source forest's distinct revision set must equal the record's publication
set. Current observations from the original local Package owner must match each exact
winner ID and sequence, including repeated revisions; one matching duplicate cannot hide
a conflicting duplicate. Catalog order may differ from source order. Parsing or matching
these rows does not establish publication, current trust or participant coverage.

The original 112-byte [Native Action Reference](native-action-reference-v1.0.md) keeps its
source ObjectId, realm and declaration name. Resolution additionally checks that reference
belongs to this independently approved Assembly's exact source, then uses the original
checked deployment and LoadPlan. No name/latest-Head fallback or reverse LoadPlan reference
is added to the Assembly record.

This version describes local publications in the same StoreId. Cross-store Package
retention is not represented. Each complete Package winner's content/index/fragment and
provenance closure remains with its original Package owner. M1 retains published claims
and full history, with GC deferred. The assembler must independently verify that durable
contract and hold its own source/record/journal references before AssemblyHead publication;
a nested ObjectId is not a recursive strong Ref and cannot substitute for those steps.

Codec/recovery-core acceptance does not deliver claims, operation journal/CAS recovery,
Head publication, BP1/BP2 selection, SYSTEM grants, User admission, NamespaceHandle, MM
Prepared, ordinary Start or guest acceptance. Their implementation remains in the original
[F1 persistence window](../../../openspec/changes/c5-native-application-launch/assembly-persistence-design.md).
