# Assembler operation journal v2.0

The workspace assembler uses one authenticated RawStore Ref for Assembly and blueprint
Selection operations. Its key remains BLAKE3 of `ScriptOS Assembly Operation Head v1` plus
one NUL byte. This is a hard format cut: a v2 decoder rejects v1 records. The Ref names
the complete operation history; it is not a second AssemblyHead or a launch grant.

## Record

Each record is exactly 224 bytes. Integers are little-endian. The RawStore ObjectId hashes
the complete payload through the original RawStore object domain.

| Offset | Bytes | Field |
|---:|---:|---|
| 0 | 8 | magic `SOSAOJ02` |
| 8 | 2 | version `2` |
| 10 | 2 | record bytes `224` |
| 12 | 1 | phase: Prepare `1`, Committed `2`, Aborted `3` |
| 13 | 1 | kind: Assembly `1`, Selection `2` |
| 14 | 2 | zero |
| 16 | 8 | journal ordinal, `1..u64::MAX-1` |
| 24 | 32 | previous journal record ObjectId |
| 56 | 32 | nonzero authenticated local StoreId |
| 88 | 8 | nonzero stable local WorkspaceId |
| 96 | 32 | nonzero original business operation token |
| 128 | 32 | exact base AssemblyHead ObjectId, or zero for absence |
| 160 | 8 | exact base AssemblyHead Ref sequence, or zero for absence |
| 168 | 32 | nonzero candidate object ID: Assembly record or Selection record, according to kind |
| 200 | 8 | exact candidate object bytes |
| 208 | 8 | committed AssemblyHead Ref sequence for committed Assembly; zero otherwise |
| 216 | 8 | zero |

The base pair is both zero or both nonzero. A nonzero base sequence is below `u64::MAX`.
Candidate and base IDs differ. Assembly candidates have the Native Assembly record length
range; Selection candidates are exactly 128 bytes and require a nonempty AssemblyHead base.
Only a committed Assembly writes a nonzero committed Head sequence, strictly later than
its base. Unknown kind, phase, version, length, reserved bytes and trailing bytes fail.

## History and commit

The genesis operation is Assembly Prepare at ordinal one with absent base and previous ID.
Odd ordinals are Prepare; even ordinals are terminal. Each adjacent record has the same
store and workspace, exact previous ObjectId, consecutive ordinal and alternating phase.
A terminal preserves its Prepare's kind, token, base, candidate ID and length. The next
Prepare has a fresh token and the previous terminal's resulting AssemblyHead: a committed
Assembly produces its candidate and committed Head sequence; Aborted and all Selection
terminals preserve the base. Full history rejects reuse of any earlier Prepare token.

Assembly publication retains the v1 order: durable candidate and Prepare, AssemblyHead
CAS, then terminal journal Ref CAS. Selection publication durably retains its candidate
and complete required closure before Prepare; its committed terminal journal Ref CAS is
the atomic next-start/last-usable commit. Selection does not mutate AssemblyHead. A pending
Selection Prepare leaves the prior committed Selection effective. Recovery walks the full
authenticated journal and returns the most recent committed Selection terminal; it never
infers a selection from a dangling object or pending Prepare.

Recovery authenticates store, workspace, session anchor and both Heads; reads complete
claimed history into bounded private scratch; checks original IDs, sequence and links;
then reconciles the current record with the exact AssemblyHead. Selection phases require
the Head to equal their base. Assembly Prepare with unchanged base remains pending;
Assembly Prepare with its candidate and a later Head sequence has observed a commit and
still requires its original terminal. Committed Assembly requires its exact recorded
candidate and Head sequence. Any other Head drift fails.

The codec and recovery core grant no management, launch or publication authority. The
assembler adapter must authenticate operation origin, independently verify candidate
and complete source/package closure, obtain durable claims and business references,
and obey the original RawStore invocation and CAS recovery contracts. A token lookup is
only a historical fact. Configuration and Selection record formats are specified in
[blueprint-selection-v2.0.md](blueprint-selection-v2.0.md).
