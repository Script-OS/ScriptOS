# Service blueprint DAG v3.0

> BP1 default loader's authority-free configuration bytes. Parsing proves only canonical
> structure and valid target-reference encoding. It does not authorize an action, prove source
> approval, grant capabilities, reserve resources, or start a service. The target record is
> [Native Target Reference v1.0](native-target-reference-v1.0.md).

The default codec accepts only v3; earlier DAG byte formats are rejected. Boot source selection
continues to use the original Action Reference before Assembly publication.

## Bounds and header

All integers are little-endian; reserved bytes and unused reference bytes are zero. There is no
trailing data. Nodes are ordered by strictly increasing nonzero `node_id`; edges are ordered by
strictly increasing `(dependent, prerequisite)` and a pair cannot appear twice. At least one
node and one `required_target` are required. The graph has at most 64 nodes and 2016 edges.
The maximum encoding is `32 + 64×240 + 2016×12 = 39,584` bytes, below the RawStore single
Object payload ceiling of 256 KiB. This structural maximum is not a runtime resource grant.

| Region | Offset | Bytes | Contents |
|---|---:|---:|---|
| header | 0 | 8 | ASCII `SOSDAG03` |
| | 8 | 2 | version `3` |
| | 10 | 2 | header bytes `32` |
| | 12 | 4 | exact total bytes |
| | 16 | 2 | node count `1..=64` |
| | 18 | 2 | edge count `0..=2016` |
| | 20 | 1 | workspace kind: `1` SYSTEM, `2` normal |
| | 21 | 11 | zero |
| nodes | 32 | `node_count×240` | records ordered by node ID |
| edges | after nodes | `edge_count×12` | records ordered by endpoint pair |

Each 240-byte node is:

| Node offset | Bytes | Field |
|---:|---:|---|
| 0 | 4 | nonzero `node_id:u32`, local to this graph |
| 4 | 1 | `required_target:u8`, either 0 or 1 |
| 5 | 3 | zero |
| 8 | 144 | exact [Native Target Reference](native-target-reference-v1.0.md) |
| 152 | 88 | 11 `u64` ResourceLimits fields in existing order |

The limits order is `period_ns`, `cpu_time_ns`, `io_bytes`, `virtual_pages`, `preserve_pages`,
`resident_pages`, `io_queue_entries`, `processes`, `threads`, `handle_entries`, and
`inbound_invocations`. Both `ResourceLimits::is_well_formed` and its
`MemoryPageLimits::is_well_formed` check must pass.

The target reference pins the full immutable Assembly record, original source selection, realm
and declaration name.
The DAG therefore carries no duplicate PackageRevision digest, package entry ordinal, host
instance ordinal, or independent declaration permission. `node_id` only connects graph edges;
it is not a process ID, handle, Action identity, or grant.

## Edges and graph meaning

Each 12-byte edge contains `dependent:u32` at offset 0, `prerequisite:u32` at 4, `kind:u8` at 8,
and three zero bytes at 9..11. Both endpoints must name different nodes in this graph. The union
of edge kinds must be acyclic.

`kind=1 Requires` waits for the prerequisite's exact Ready and propagates its failure to the
dependent. `kind=2 StartAfter` orders initiation only; it neither waits for Ready nor propagates
failure. Both kinds participate in cycle detection. `required_target=1` marks a node required
for this graph's completion and last-usable decision; the node and all of its `Requires`
prerequisites still need their original owners' exact Ready facts.

This is one local workspace service graph. It does not encode cross-VM handles, Foundation or
WorkspaceSeed status, source approval, service authority, or resource reservations.

## Validation and launch admission

`shared::service_blueprint` rejects malformed magic/version, lengths and capacities, reserved
bytes, invalid native-target references, node/edge ordering, missing endpoints, and cycles.
`encode_into` writes to caller-owned memory and reuses the parser as its acceptance check. A
parsed reference remains only a borrowed value inside the DAG; parsing does not retrieve the
Assembly/source objects or authenticate their committed eligibility and publisher.

Before any node launch, the owning loader/assembler must compare the graph workspace and each
exact target against independently approved local Assembly/source, complete checked deployment,
current Package publications/trust, provider and scoped grant or User admission. It must perform
whole-graph admission and compare each claimed resource ceiling against
the approved parent budget; the budget's page-to-byte conversion must be representable. Child
ceilings may overlap: this comparison does not reserve their sum. Real reservations and actual
aggregate demand remain with the original assembler/MM/PM owners and must be checked before the
first launch side effect. The `check_admission` callback accepts only independent checks; graph
fields cannot create authority.

System grant production, User admission, complete source approval, and whole-graph admission
before the first launch remain open in their existing owners. BP2 also remains responsible for
the assembler-owned immutable config, next-start, last-usable and actual-instance records and
their complete closure retention. A containing DAG reference does not recursively retain its
Assembly record, source or Package closure, and no Head fallback is allowed. BP1/BP2/BP3
production and consumer integration remain open; this codec is not evidence that those gates have shipped.
