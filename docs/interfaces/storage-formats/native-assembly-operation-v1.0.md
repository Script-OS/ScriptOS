# Native Assembly operation journal v1.0

This authority-free codec records the existing workspace assembler's original selection
operation. It performs no I/O, closure acquisition, activation authorization or cancellation.
The actual AssemblyHead remains the only public selection linearization point. Its separate
operation journal Head uses BLAKE3 of `ScriptOS Assembly Operation Head v1` plus one NUL byte,
in the same authenticated local assembler RawStore domain. Neither Head is PreparationHead.

## Encoding

Exactly 224 bytes; integers are little-endian. Unknown versions/phases, reserved bytes,
incorrect length and trailing bytes are rejected. The original RawStore ObjectId hashes the
full payload using the original RawStore object domain.

| Offset | Bytes | Field |
|---:|---:|---|
| 0 | 8 | magic `SOSAOJ01` |
| 8 | 2 | version `1` |
| 10 | 2 | header bytes `224` |
| 12 | 1 | phase: Prepare `1`, Committed `2`, Aborted `3` |
| 13 | 3 | zero |
| 16 | 8 | journal ordinal, `1..u64::MAX-1` |
| 24 | 32 | previous journal record ObjectId |
| 56 | 32 | nonzero authenticated local StoreId |
| 88 | 8 | nonzero stable local WorkspaceId |
| 96 | 32 | nonzero original business operation token |
| 128 | 32 | exact base AssemblyHead ObjectId, or zero for absence |
| 160 | 8 | exact base Ref sequence, or zero for absence |
| 168 | 32 | nonzero candidate Native Assembly record ObjectId |
| 200 | 8 | candidate bytes, original record `112..=4720` |
| 208 | 8 | original committed AssemblyHead sequence, otherwise zero |
| 216 | 8 | zero |

Base ID and sequence are both zero for absence, or both nonzero with sequence below
`u64::MAX`. Half-zero pairs are rejected. Candidate differs from base: this format records
actual selection changes. It does not grant a no-change activation result. Committed sequence
is nonzero, below `u64::MAX`, and strictly later than base; Prepare/Aborted encode zero.

Odd ordinals are Prepare and even ordinals are terminal. Ordinal one is the genesis Prepare
with zero previous and absent base; all other previous IDs are nonzero. An ordinal is neither
a RawStore mutation operation ID nor a raw Ref sequence or runtime AssemblyRevision.

## Complete history and current Head

Adjacent records have the same store/workspace, ordinal plus one, exact previous ObjectId,
and alternating phases. A terminal preserves its Prepare's token, base, candidate and length.
The next Prepare uses a different token and exactly the previous terminal's resulting Head:
candidate/original committed sequence for Committed, original base for Aborted. Full history
also rejects reuse of any older Prepare token. M1 retains the full chain and all original claims;
there is no operation registry, checkpoint or GC in this window.

Recovery independently authenticates the local store/workspace, current session anchor and
both actual Heads, then reads complete claimed journal objects into bounded private scratch.
Every stored base/committed Ref precedes the current journal Head; observed Refs cannot exceed
the session anchor. Short reads, missing history, wrong IDs/scope and exhausted scratch fail.
Journal absence is valid only with AssemblyHead absence; it cannot hide an orphaned live Head.

Only the current record is reconciled with today's AssemblyHead. Prepare with exact unchanged
base remains pending, never implicitly aborted. Prepare with exact candidate and a Head sequence
strictly later than its journal Head is observed Committed, but still needs the original terminal.
Committed requires the exact candidate and original committed sequence, earlier than its terminal
journal Head. Aborted requires the exact base. Other Head/sequence drift is recovery failure.
Historical results retain their original meaning after a later operation changes AssemblyHead.

Knowing a token grants no query or activation right. The Native adapter must separately authenticate
the operation, verify the complete candidate/source and original Package published closure, retain
all local record/source/journal claims and business references, and complete original invocation
custody before a real write/CAS. This codec/recovery acceptance does not deliver those obligations,
Head publication, ordinary launch, NamespaceHandle, grants, guest or M1 acceptance.

## Original machine-selected Native writer

The existing assembler's domain-4 adapter consumes only its opaque private candidate after
the complete original Package/current-trust/graph/source Action consumer, final Clock, temporary
value drop and successful MM outer-binding clear. This machine input supplies no ordinary
launch or query authorization. PreparationHead keeps its independent responsibility.

Each local retained object uses a permanent business Ref key: BLAKE3 of
`ScriptOS Assembly Retention v1` plus one NUL byte, one kind byte (`1` source, `2` record,
`3` journal), and the full 32-byte RawObjectId. An ObjectPut internal claim is also required;
a Ref alone never authorizes an object read. Existing candidate references require full byte
comparison. Missing or corrupt historical claims/references fail without repair. For each
historical journal, its record Ref predates the journal's own retention Ref; its source Ref
and all Package publication sequences predate the record Ref. Package M1 permanently retains
every published winner, content/index/fragment/provenance and the entire publication history.

A new token is BLAKE3 of `ScriptOS Machine Assembly Operation v1` plus one NUL byte, the
32-byte StoreId, little-endian WorkspaceId, full previous journal Head ObjectId (zero at
genesis), and full candidate record ObjectId. Historical token reuse is still rejected.
Local source/record and the Prepare journal's claim/Ref precede Prepare's journal-Head
publication. Each journal's claim/Ref precedes its own journal-Head publication. Exact
AssemblyHead CAS remains the selection linearization point; the original Committed terminal
is constructed and appended after that CAS. Pending candidate observation appends that same terminal without a
second Head CAS; unchanged base resumes the original operation, and a different pending
candidate fails. This bootstrap writer makes no cancellation decision.

The original arena bounds complete history independently of stored ordinals. Page-rounded
caller scratch, maximum source/record and both history/Ref-sequence arrays must fit together.
Before any new mutation, actual reservation includes the next full pair, or the one original
pending terminal. At the original 64 × 32768-byte arena and maximum 256 KiB scratch,
6582 records fit; 6584 require another page and fail. NoChange still reads the complete
history and all retained local closures. All Raw requests share one absolute Clock end and
finite request budget. Unknown effects stop the current incarnation; MM clear and the final
Clock must both succeed before the adapter returns success, including after a durable commit.
