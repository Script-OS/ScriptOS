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
