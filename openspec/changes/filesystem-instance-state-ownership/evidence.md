# Filesystem instance ownership evidence

## Call-site audit and implementation

The former `ramfs::global()` had five production uses, all in `service-vfs`: `TmpMount::root_inode`, tmp mkdir clock, and tmp write clock/walk. `ramfs::init()` and `fs::init()` ran after GO; the latter registered static Lore/Tmp descriptors in a mutable global registry. No production path called registry `look_up` or a descriptor `create`; `match_mount` and `backend_fs` already performed dispatch through the immutable mount table.

`service-vfs::rust_main` now constructs one `RamFs::new()` after GO and keeps it across the request loop. `handle_fs`, `dispatch`, `backend_fs`, tmp write and tmp mkdir borrow that same instance. `RamFs` itself implements `FileSystem`, so the stateless `TmpMount` and unused descriptors were removed. The `fs` crate no longer exposes a safe global RamFs, mutable registry, or empty init chain; the pure `FsProperties`/`planned_names` description and `STATIC_MOUNTS` remain.

The old nested store/blk/cap reply waits can receive PM shutdown while no `&RamFs` is in their signature. Shutdown still immediately enters the PM exit protocol. During the approval wait, a late FS command receives `ERR_STORE` rather than reentering the filesystem through a fabricated global reference; mounts metadata remains answerable. This is a retained-service teardown behavior change and is confined to the period after shutdown has been requested.

## Verification

`cargo test -p fs --lib` passed 23 tests with a dedicated target. A new host regression shows one RamFs instance retains a written file across separate root/walk accesses while another instance cannot see it. `cargo check -p fs` with default and `disk` features passed. The actual `service-vfs` bin passed `cargo check --locked --offline` for `riscv64gc-unknown-none-elf`. `cargo fmt -p fs -- --check`, `rustfmt --check` for `service_vfs.rs`, and `git diff --check` passed.

Two negative host compilations used the newly built `fs` rlib. Calling `ramfs::global()` fails with E0425; moving a local `RamFs` into `std::thread::spawn` fails with E0277 because its `Rc<RefCell<_>>` is not `Send`. These are compile-only checks, not attempts to execute a data race. The dedicated host and RV64 Cargo targets were cleaned after verification.

No mainline guest tmpfs or shutdown request was run. The independent `legacy-boot-image-hpa-overlap` blocks the retained guest startup chain. Source routing and RV64 compilation establish instance reachability, while the host test establishes instance isolation and retention; neither is a guest request trace.
