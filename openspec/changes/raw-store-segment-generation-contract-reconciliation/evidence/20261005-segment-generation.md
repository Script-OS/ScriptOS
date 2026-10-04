# RawStore segment generation evidence (2026-10-05)

This note reconciles the existing lifecycle contract and implementation facts. It does not implement or authorize segment cleaning.

## Format contract

[RawStore v1.1 §8](../../../../docs/interfaces/storage-formats/raw-store-v1.1.md) defines the lifecycle as `Free(g) -> Active(g+1) -> Sealed(g+1) -> Cleaning(g+1) -> Free(g+1)`. The segment header is an immutable generation fact: only `Free(g) -> Active(g+1)` writes the next header; Active/Sealed/Cleaning/Free transitions keep that same generation and do not rewrite its header. Data slots remain write-once for the lifetime of one generation. Reuse follows Cleaning/Reclaim and the later Free-to-Active activation, which binds new contents to a new generation/header.

## Architecture copy and current authoring

The former [architecture §8 conclusion](../../../../docs/architecture/storage/persistent-raw-store.md) conflated Cleaning-to-Free with the generation increment. It now keeps `Cleaning(g) -> Free(g)` at the same generation and places the increment/header write at `Free(g) -> Active(g+1)`. Existing COW root publication, reference retirement, two Flush/anchor durability ordering, and `(offset, generation, digest)` ABA protection remain required.

[`raw_store_proposed_segment_fact`](../../../../crates/shared/src/raw_store.rs) checked-increments `segment_generation` only when the proposed page plan activates a segment whose current state is Free and which receives new pages. A non-activated segment retains its generation/header fact. This is shared authoring evidence for activation; it is not a cleaner, physical offset-reuse, or power-loss proof.

## C5 reclamation boundary

[D137](../../../../docs/decisions/D137-workspace-persistent-fork.md) places physical reclamation after M1: M1 provides logical deletion and explicit refusal at full capacity, without promising space refunds. The local [C5 raw-store reclamation proposal](../../c5-raw-store-space-reclamation/proposal.md) and its design remain `PROPOSED / M1 post-backlog`, with apply closed. Their candidate cleaner requirements are context only; this sync does not implement, validate, or change that proposal.

The original [RawStore audit R25](../../poc-to-target-cutover/reviews/20261003-persistent-raw-store.md) records the architecture/format conflict and explicitly says no cleaner was implemented. Its 101 existing host tests cover shared authoring and service/packaging behavior, not physical GC or actual device power-loss at reclaim points.

## Scope

Only the architecture §8 closing paragraph and this OpenSpec change are updated. No format bytes, Rust, current root behavior, allocation/header layout, C5 apply state, or unrelated architecture hunks changed.
