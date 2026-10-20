# Blueprint configuration v2.0 and selection v1.0

BP2 uses two canonical byte records within the existing workspace assembler's metadata.
They describe immutable configuration and the separate next-start/last-usable facts. They
do not create another Head, publisher, configuration service, or transaction owner.
The current preparation Head is not switched by this codec.

All integers are little-endian. Unknown versions, nonzero reserved bytes, inconsistent
lengths and trailing bytes are rejected. Raw ObjectIds are the original 32-byte content
identities, not PackageRevisions or Assembly digests. Integrity, durable publication and
the raw domain are supplied by the original RawStore and assembler owners.

Only configuration v2 is accepted; v1 configuration is rejected. The separate selection
record retains version 1 and its original 128-byte layout.

## Immutable configuration record

The record is at most the existing RawStore Object payload ceiling of 256 KiB.

| Offset | Bytes | Field |
|---:|---:|---|
| 0 | 8 | magic `SOSBCF02` |
| 8 | 2 | version `2` |
| 10 | 2 | header bytes `192` |
| 12 | 4 | exact total record bytes |
| 16 | 8 | nonzero stable local WorkspaceId |
| 24 | 8 | nonzero configuration revision |
| 32 | 144 | exact [Native Target Reference v1.0](native-target-reference-v1.0.md) for the ordinary SYSTEM loader |
| 176 | 4 | raw dependency object count |
| 180 | 4 | opaque configuration payload bytes |
| 184 | 8 | reserved, zero |
| 192 | `32 × count` | declared raw dependency ObjectIds |
| next | payload bytes | exact loader-specific configuration |

The loader reference must have the System realm. The selected loader uses ordinary SYSTEM
launch before User admission, as required by [M1 composition §2.1](../../architecture/lifecycle/m1-runtime-composition.md#21-有限自举seed复用一次性物化).
A well-formed User reference is rejected in both parser and encoder for this use. This
does not change the embedded original Action Reference or permit User targets without admission in
a DAG; a System loader reference still requires its independently approved machine grant.

Dependency ObjectIds must be nonzero, unique and strictly ordered by their byte values.
Both the loader's exact Assembly record ObjectId and original source ObjectId must occur in
this list. The parser checks this necessary structural condition: it cannot prove the list is the complete source,
package, provenance and provider closure. The assembler must independently derive and
compare the complete Assembly record, source, package, provenance and provider closure through
the original checked composition and package owners before accepting a selection. No copied PackageRevision or host instance ordinal replaces
the source reference's original resolution contract.

The payload is opaque to this codec and may be empty for a loader that accepts no
configuration. The default loader separately parses [DAG v3](service-blueprint-dag-v3.0.md),
checks the independently approved workspace and all exact targets, and performs graph-wide
admission before the first launch. Another loader can use its own format. The read-only
Start view covers only the exact payload slice and binds its length, content identity and
configuration revision through the original [loader contract](../service-protocols/workspace-loader-v1.0.md);
parsing a slice does not create or authorize the loader's read-only configuration view.

The entire configuration record is an immutable RawStore Object. Selection pointers name
that whole object's original RawStore ObjectId. The embedded target names its Assembly record;
its Action source ObjectId names the complete `SOSWSEL2` source independently; these ObjectIds identify distinct payloads.
Neither a nested reference nor this dependency list recursively retains objects.

## Assembler selection record

This record is exactly 128 bytes. It records both persistent facts together for the same
owner; it does not allocate a new Ref key or publication path.

| Offset | Bytes | Field |
|---:|---:|---|
| 0 | 8 | magic `SOSBSL01` |
| 8 | 2 | version `1` |
| 10 | 2 | header/record bytes `128` |
| 12 | 4 | exact total record bytes `128` |
| 16 | 32 | nonzero RawStore StoreId |
| 48 | 8 | nonzero stable local WorkspaceId |
| 56 | 8 | reserved, zero |
| 64 | 32 | nonzero next-start configuration record ObjectId |
| 96 | 32 | last-usable configuration record ObjectId, or all zero for absence |

The two pointers may be equal. An absent last-usable does not change the next-start
pointer, and a damaged or unavailable next-start never selects last-usable implicitly.
Selection has no second revision counter: publication uses the original exact Ref
object/sequence CAS and mutation operation/receipt contract.

The owner must compare StoreId with its authenticated raw session, WorkspaceId with its
independently authorized local workspace, and each selected configuration's exact raw
ObjectId and WorkspaceId before use. A matching record cannot grant management or launch
authority. The loader's System realm remains a declaration requiring its original machine
grant; User DAG targets separately require original Identity admission.

The assembler StartupData `kind=2` provisioning prefix carries an independent 32-byte
initial Selection ObjectId after the 272-byte Native source selector. Zero means no initial
locator. The signed BootRoot image authenticates this exact byte field as a machine input;
it is a locator, not a selection commit, RawStore claim, management grant or ordinary launch
approval. MM has no such field. The runtime still has to read and validate the object and its
complete checked closure before committing the initial Selection journal operation.

## Publication, running instances and retention

WorkspaceId is stable persistent scope. Boot generation, WorkspaceGeneration, actual
loader instance and report sequence are runtime facts and must be bound by the original
Start/observation owners; they are not inferred from these durable records.

Before next-start publication, the assembler must independently validate the loader,
configuration and complete required closure, then durably obtain the original domain's
object/package claims. It publishes through the same owner metadata CAS only after those
contracts succeed. Raw ObjectPut creates a domain claim; there is no new Retain opcode.
Replies with unknown effects are resolved using the original operation ID, without a new
ID or speculative retry. The running loader retains its previously selected exact object
and read-only view when next-start changes.

Last-usable publication additionally requires authenticated reports from the exact loader
instance and independent validation of every declared required target. The parser can
represent a last-usable pointer but cannot establish that fact. Failed or unknown publication
keeps the previous last-usable and its closure; it cannot report durable recovery success.
Configuration, next-start, last-usable, live instances and effective readers must keep their
full required closure before the original owner releases any shared object/package claim.
Raw ReleaseObject does not inspect references nested in these bytes.

Online management requires the separate approved management grant and current session;
ordinary package/data rights, normal membership and configuration fields do not supply it.
Host offline recovery uses the same metadata only after the VM is stopped and the original
disk, records and closures are independently verified. Runtime publication, retention,
management, readiness and offline provisioning consumers remain original BP2/BP3/BP5 work.
