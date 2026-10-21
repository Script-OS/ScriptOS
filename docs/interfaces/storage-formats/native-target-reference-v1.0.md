# Native Target Reference v1.0

An ordinary SYSTEM or User target names one declaration in an exact immutable Native/headless
Assembly. This authority-free value supplies no committed eligibility, publication, retention,
admission, handle or launch grant. Boot source selection precedes Assembly publication and
continues to use the original [112-byte Action Reference](native-action-reference-v1.0.md).

## Encoding

The record is exactly 144 bytes, with no magic or trailing bytes.

| Offset | Bytes | Field |
|---:|---:|---|
| 0 | 32 | nonzero original RawStore ObjectId of the complete Native Assembly record |
| 32 | 112 | original canonical Native Action Reference: source ObjectId, realm and declaration key |

The embedded reference retains all original integer, key, zero padding and realm rules.
The Assembly record is [SOSASM01](native-assembly-record-v1.0.md); its original RawStore ObjectId
includes its complete store/workspace, source ID/length and exact Package publication winner
rows. Replacing a winner or Ref sequence changes the record and therefore the target even
when its source and Action are unchanged. This record adds no duplicate PackageRevision,
Entry, variant, provider, namespace, deployment key, host input ordinal or LoadPlan digest:
the complete checked source fixes those choices.

## Resolution and independent owner checks

The local owner fetches this exact record and source through its authenticated RawStore
context. It checks their complete ObjectIds, lengths, local StoreId and independent WorkspaceId,
then independently checks the complete signed Package graph, current trust/publications,
owner policy and all composition inputs. The record's source must equal the Action's source.
The original source resolver compares the full SOSWSEL2 projection against the checked
composition and selects the unique `(workspace, realm, declaration name)` before deriving the
original NativeLoadPlan. No later Head, newer publication winner or name lookup can repair an
old target.

A retained object or well-formed Prepare/Aborted candidate does not establish committed
eligibility. The actual owner must authenticate its original approved commit/selection history
before accepting the target for launch; parsing this reference or checking a load plan cannot
make that decision. Ordinary SYSTEM additionally needs the original machine scoped grant;
User targets need original Identity admission. Both use the common sealed Start transaction
and independent resource admission before its first launch side effect.

AssemblyRevision and PackageInstanceId remain local nonzero `u64` runtime names allocated
by their original owner. They are neither recovered from this format nor formed by truncating
its 32-byte IDs or persisting host ordinals.

## Containing records and retention

[DAG v4](service-blueprint-dag-v4.0.md) nodes and [configuration v2](blueprint-selection-v2.0.md)
loader fields use this same reference. Configuration's declared dependencies must include
both the Assembly record and source ObjectIds. This is a necessary structural check, not proof
of a complete approved or retained closure. The original configuration, next-start,
last-usable, live-instance and reader owners retain the complete record/source/Package closure
before releasing any shared claim. Nested references do not recursively retain objects.

The codec and checked host resolver do not establish runtime launch, grant, committed
eligibility or M1 completion. Those remain F1/F2/BP1/BP2 consumer gates.
