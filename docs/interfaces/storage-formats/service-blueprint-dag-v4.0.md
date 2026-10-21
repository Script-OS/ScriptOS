# Service blueprint DAG v4.0

> BP1 default loader's authority-free configuration bytes. Parsing proves only canonical
> structure and valid target-reference encoding. It does not authorize an action, prove source
> approval, grant capabilities, reserve resources, or start a service. The target record is
> [Native Target Reference v1.0](native-target-reference-v1.0.md). The v3 contract remains in
> [Service blueprint DAG v3.0](service-blueprint-dag-v3.0.md) as historical format documentation.

The default codec accepts only v4; earlier DAG byte formats are rejected. Boot source selection
continues to use the original Action Reference before Assembly publication.

## Bounds and header

All integers are little-endian; reserved bytes and unused reference bytes are zero. There is no
trailing data. Nodes are ordered by strictly increasing nonzero `node_id`; edges are ordered by
strictly increasing `(dependent, prerequisite)` and a pair cannot appear twice. At least one
node and one `required_target` are required. The graph has at most 64 nodes, 2016 edges, and
65,536 argument-blob bytes. Its maximum encoding is
`32 + 64×248 + 2016×12 + 65,536 = 105,632` bytes, below the RawStore single Object payload
ceiling of 256 KiB. This structural maximum is not a runtime resource grant.

| Region | Offset | Bytes | Contents |
|---|---:|---:|---|
| header | 0 | 8 | ASCII `SOSDAG04` |
| | 8 | 2 | version `4` |
| | 10 | 2 | header bytes `32` |
| | 12 | 4 | exact total bytes |
| | 16 | 2 | node count `1..=64` |
| | 18 | 2 | edge count `0..=2016` |
| | 20 | 1 | workspace kind: `1` SYSTEM, `2` normal |
| | 21 | 11 | zero |
| nodes | 32 | `node_count×248` | records ordered by node ID |
| edges | after nodes | `edge_count×12` | records ordered by endpoint pair |
| arguments | after edges | `0..=65,536` | canonical concatenation of nonempty per-node argv blobs |

The fixed prefix ends at `32 + node_count×248 + edge_count×12`. The exact total length equals
that prefix plus the argument-blob byte count.

## Node records

Each 248-byte node is:

| Node offset | Bytes | Field |
|---:|---:|---|
| 0 | 4 | nonzero `node_id:u32`, local to this graph |
| 4 | 1 | `required_target:u8`, either 0 or 1 |
| 5 | 3 | zero |
| 8 | 144 | exact [Native Target Reference](native-target-reference-v1.0.md) |
| 152 | 88 | 11 `u64` ResourceLimits fields in existing order |
| 240 | 4 | `arguments_offset:u32`, relative to the argument region |
| 244 | 4 | `arguments_length:u32`, encoded argv blob length |

The limits order is `period_ns`, `cpu_time_ns`, `io_bytes`, `virtual_pages`, `preserve_pages`,
`resident_pages`, `io_queue_entries`, `processes`, `threads`, `handle_entries`, and
`inbound_invocations`. Both `ResourceLimits::is_well_formed` and its
`MemoryPageLimits::is_well_formed` check must pass.

An empty argv has `arguments_offset=0` and `arguments_length=0`. Nonempty argv blobs are packed
without gaps in node order. Each nonempty node's offset equals the cumulative length of prior
nonempty blobs; ranges must remain within the argument region, and the last range ends exactly
at its end. This makes offsets and trailing bytes canonical.

## Explicit argv encoding

An empty byte slice means `argc=0`. Otherwise a node's argument blob is:

| Blob offset | Bytes | Field |
|---:|---:|---|
| 0 | 2 | `argc:u16`, greater than zero |
| 2 onward | repeated | `arg_length:u16` followed by exactly that many UTF-8 bytes |

Arguments appear in argv order. At most 256 arguments are allowed, each at most 4,096 bytes;
the corresponding no-environment StartupData must fit its 65,536-byte ceiling. Argument data
must be valid UTF-8 and contain no NUL byte. The count and lengths must consume the blob exactly;
zero-length argument strings are allowed. The blob is the exact caller-provided argv sequence;
the codec does not derive `argv[0]` from an Action or target reference.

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
bytes, invalid native-target references, invalid or noncanonical argument ranges and blobs,
node/edge ordering, missing endpoints, and cycles. `encode_into` writes to caller-owned memory
and reuses the parser as its acceptance check. A parsed reference remains only a borrowed value
inside the DAG; parsing does not retrieve the Assembly/source objects or authenticate their
committed eligibility and publisher.

Before any node launch, the owning loader/assembler must compare the graph workspace and each
exact target against independently approved local Assembly/source, complete checked deployment,
current Package publications/trust, provider and scoped grant or User admission. It must perform
whole-graph admission and compare each claimed resource ceiling against the approved parent
budget; the budget's page-to-byte conversion must be representable. Child ceilings may overlap:
this comparison does not reserve their sum. Real reservations and actual aggregate demand remain
with the original assembler/MM/PM owners and must be checked before the first launch side effect.
The `check_admission` callback accepts only independent checks; graph fields cannot create
authority.

System grant production, User admission, complete source approval, and whole-graph admission
before the first launch remain open in their existing owners. BP2 also remains responsible for
the assembler-owned immutable config, next-start, last-usable and actual-instance records and
their complete closure retention. A containing DAG reference does not recursively retain its
Assembly record, source or Package closure, and no Head fallback is allowed. BP1/BP2/BP3
production and consumer integration remain open; this codec is not evidence that those gates have
shipped.
