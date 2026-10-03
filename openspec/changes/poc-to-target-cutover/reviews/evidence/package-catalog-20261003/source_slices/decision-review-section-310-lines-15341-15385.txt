## 310. Host Borrow ceiling 0→1 (block precedent) (2026-09-16)

Date: 2026-09-16. Host-only. Independent architect review of coder cut. 5.7 stays `[ ]`.

### What changed

Same 2026-09-08 block mechanism. Encode `operation_budget_ceiling: 1` **and**
policy `maximum_operation_budget: 1` together:

- `raw_store_service::encode_buffer_descriptor` (DescribeSession / ReadObjectRange /
  ReadRef / WriteObjectChunk)
- `package_catalog_service` / `identity_service` descriptor encode
- `raw_store_buffer_rule` / `package_invocation_rule` / `identity_invocation_rule`

Kernel tests next to `qemu_block_io_descriptor_budget_matches_policy_and_source_grant`:
live encode → policy admits → parent grant 1 `restrict` then `permits(READ, now, 1)` Ok;
rewritten 0 → BudgetExceeded; rewritten 2 → `!admits`.

`named_c3_c4_ready_facts` pin moved `ffe660…` → `7fb22e61…` because Package/Identity
ready contracts hash these rules. Independent re-run printed that digest and passed.
`package_boot` / `identity_boot` independent preimage tests passed.

Not changed: Occupied helper, `permits(..., 1)`, MM `buffer_operation_budget`, RNG encode,
kernel ELF, frozen/layout16/Occupied raws, launch window, epoch.

### Independent evidence

`cargo test -p sos-kernel --lib descriptor_budget` → 4 passed.
`cargo test -p shared --features boot-handoff --lib named_c3_c4_ready_facts` → ok,
print `NAMED_READY_FACTS=[7f, b2, 2e, 61, … 8b, c7, 90, 7d]`.
`cargo test -p shared --features boot-handoff --test package_boot --test identity_boot` → 8 passed.
Frozen `3dc4260c…` / layout16 `de464f53…` / Occupied `33dcaaf7…` intact. HEAD `5ec71a9`. No commit.

### Next

Rebuild Native ELFs (at least raw-store/package/identity; official pipeline is all eleven)
+ `build-c3-profile-source` from those ELFs + **new-path** signed raw via `build-c3-raw-image`.
Keep Occupied kernel `1b2d4691…` as object 45. Same epoch-6 boot signing key, epoch 7, 120 s.
Do **not** overwrite frozen / layout16 / Occupied pristine. Then light GDB: describe
`0x6950` must not be untolerated 7.

### Limits

Does not prove 5.7. Guest still runs ceiling-0 Native ELFs until the new raw exists.

