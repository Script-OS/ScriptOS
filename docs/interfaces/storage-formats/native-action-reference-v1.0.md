# Native Action Reference v1.0

Boot source selection uses this original record before Assembly publication. Ordinary targets
embed it inside [Native Target Reference v1.0](native-target-reference-v1.0.md), which also pins
the complete immutable Assembly record.

This fixed-width record identifies one declaration in an immutable, complete workspace
selection. It names source bytes, a deployment realm, and an action declaration key. It is
not an `ActionHandle`, a PackageRevision, an authorization token, or proof that the source was
published or approved.

## Encoding

All integers are little-endian. The record is exactly 112 bytes; there is no magic or trailing
data.

| Offset | Bytes | Field |
|---:|---:|---|
| 0 | 32 | `sourceObjectID`: nonzero raw ObjectId of the complete source selection |
| 32 | 1 | realm tag: `1` System, `2` User |
| 33 | 1 | `nameLength`, in UTF-8 bytes, `1..=64` |
| 34 | 6 | reserved, zero |
| 40 | 8 | User ID for tag 2; zero for System |
| 48 | 64 | declaration key bytes, followed by zero padding |

The key must be a valid declaration key: nonempty, at most 64 bytes, UTF-8, without a
slash, backslash, control byte or DEL, and not equal to `.` or `..`. System uses tag 1 and no User ID; User uses tag 2
and a nonzero User ID. Unknown tags, malformed keys, and nonzero reserved/padding bytes are
rejected.

## Source identity and resolution

The source is the exact `SOSWSEL2` workspace-selection projection generated from the original
checked Native-only, headless owner composition. It is complete for that workspace selection,
including the checked composition represented by the owner; its producer enforces the raw
Object payload ceiling of 256 KiB. Its ObjectId is the existing raw-store content identity:
Blake3 over `ScriptOS RawStore Object v1` plus one NUL byte, followed directly by the payload
bytes. That raw algorithm adds neither a payload-length prefix nor a RawStoreDomainId or
another selection-specific digest domain. It is not the Assembly content digest.

Realm, workspace, policy domain, publication authority, and retention are supplied or checked
by their existing independent owners. This reference does not embed those permissions or
authenticate a raw-store read. Resolution fetches the source through an independently approved
raw domain, checks its exact raw ObjectId, re-encodes and compares the complete source against
the independently checked local composition, then resolves the exact realm and declaration
name. The resulting checked Action is passed through the original LoadPlan path. Re-encoding
is not standalone evidence retrieval or source authentication; the resolver has no fallback to
a later Head.

The containing DAG/config payload does not recursively retain its own source object. The
existing assembler-owned BP2 configuration, next-start, last-usable and actual-instance owners
must retain and release the complete source/action/package closure under their original durable
contracts. A reference cannot replace those records or their retention accounting.

This record and resolution path do not mint launch authority. System grant production, User
admission, source approval, and graph-wide admission before the first launch remain open work
in the original F1/BP1/BP2/BP3 owners.
