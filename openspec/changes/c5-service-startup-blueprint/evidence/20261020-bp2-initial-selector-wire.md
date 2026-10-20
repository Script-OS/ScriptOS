# BP2 initial Selection locator: limited wire evidence (2026-10-20)

Branch: `codex/bp2-initial-selection-20261020`, after journal-v2 commit `f6783552`.

The assembler `StartupData kind=2` provisioning prefix now consists of the original
104-byte CatalogBinding, 272-byte Native source selector, and a separate 32-byte initial
Blueprint Selection Raw ObjectId. The following provenance trust preimage retains its
existing format. All-zero locator means absent; a nonzero locator is typed on decode. The
MM kind keeps its original 376-byte prefix. An old 376-byte assembler prefix fails the
canonical length gate. The signed BootRoot image authenticates the bytes, but the locator
alone grants no RawStore claim, committed selection, management authority or launch.

Verification:

- `cargo test -p shared startup_abi::tests --lib`: 9 passed.
- Targeted `boot_root` encoder/decoder test: 1 passed.
- `cargo test -p scriptos-system-services --features package-verification --lib assembler_runtime::tests`: 4 passed at the wire stage, including delivery of the independent locator.
- `cargo test -p packaging --lib`: 201 passed, 3 failed, 23 ignored after updating the manual assembler payload fixture. All three failures are identical on clean `main` at `06e1a08e` (separate temporary worktree): `approved_pm_start_endpoint_is_local_to_each_workspace_and_only_its_assembler`, `m1_pm_start_contract_is_local_single_move_and_keeps_original_prefixes`, and `package_identity_is_written_into_the_derived_root_plan`. They are existing baseline debts outside this wire slice. The temporary worktree and its Cargo target were removed.

This slice does not supply a nonzero locator in the production machine, preseed Selection
and configuration objects, validate their full closure, publish the Selection journal
operation, or hand a read-only config view to a loader. BP2 task 2.2 remains open.

The Package seed preparation now optionally returns `NodePublication` rows by mounting
the staged RawStore and reading the original Package-domain Refs. The raw-image fixture
test proves that those rows can form a canonical Assembly record for the checked Native
source, and that adding the later assembler-domain source seed leaves the Package rows
identical. `cargo test -p packaging --lib fixture_raw_layout_round_trips_and_refuses_overwrite`
passed. The M1 producer still needs to run this preparation before signing BootRoot and
bind the resulting exact Assembly/configuration/Selection identities to the final image.
The existing Assembly writer also reads every historical journal candidate as an Assembly
record, so a committed Selection would currently fail on the next Assembly write. That
history walk needs a kind-aware candidate/closure check in the same owner before a
Selection writer is enabled.

The current machine source selects the `native-content` fixture Action, and the current
system-services bin roster contains no ordinary loader. A configuration naming this
Action as its SYSTEM loader would not satisfy the BP3/default-graph contract. The F2
ordinary creator's retained physical cancellation exists, but original source/backing
lifetime and terminal settlement remain open in `c5-native-application-launch` 2.1y.2;
actual source custody and Prepared/Start are later work. Keep these dependencies on their
own changes rather than inventing a loader identity or treating a host codec as launch.

Adversarial entry check: the producer still emits the absent locator, but a nonzero
signed locator had been accepted and ignored by the assembler. The runtime selector now
rejects it as `WrongState` until the same owner reads the selected object, validates its
configuration and complete retained loader closure, and commits the Selection journal
operation. `cargo test -p scriptos-system-services --lib assembler_runtime::tests`: 4
passed. This is a fail-closed boundary, not BP2 Selection consumption.

The next bounded reader now recovers the exact 128-byte Selection and its named
configuration objects through the existing assembler RawStore client and sole owner
window. It checks the signed locator against object bytes, StoreId/workspace against the
authenticated session/context, and each configuration ObjectId, canonical v2 bytes and
workspace. A prior `last_usable` configuration is checked before `next` so the latter
borrows the one caller-owned scratch. Three pure failure/success cases plus two actual
RawStore invocation-script cases passed under dual C4/package-verification Host features,
including rejection of a mismatched authenticated session before the locator read.
The `scriptos-rv64.json` library compiled with the fixed `nightly-2026-07-20`
toolchain, `c4-memory-import,package-verification`, and offline locked dependencies;
the dedicated 251 MiB build directory was cleaned afterward. This checks the
target-gated raw wrapper, not a new ELF, signed machine image or Guest run.
At that reader-only stage, Entry did not call it and the nonzero-locator `WrongState` gate remained.
It does not verify retention Ref timing, Package/Assembly closure, loader approval or
Selection journal commit, and cannot authorize Ready. Production scratch presently
holds at most the existing source/Package bound; a complete initial config consumer
must either fit the approved DAG payload within that bound or arrange bounded parsing
before enabling the locator. The Oct20 handoff already proved a first ordinary SYSTEM
child and Completion consume; this BP2 input work follows that mainline rather than
reimplementing the PM/Namespace path.

The original `RuntimeAssemblyOwner` now checks each parsed initial SYSTEM configuration
against its committed, checked Assembly associations: the loader must equal the
machine-selected exact target, the DAG v3 must be SYSTEM, every node target must resolve
to a retained exact association, both source and Assembly IDs must appear in the sorted
configuration dependencies, and each node ceiling must fit the independent workspace
parent limit. The raw reader checks `last_usable` before `next` through this same owner
callback, so an invalid previous configuration stops before reading or using `next`.
Host positive/negative cases cover uncommitted target, wrong workspace/loader, missing
node dependency, normal DAG and excessive parent ceiling. Four pure reader cases,
two raw invocation cases and the owner case pass; the target-gated library again
compiled offline for `scriptos-rv64.json` and its dedicated 250 MiB build directory was
cleaned. This remains identity and static graph checking only: it does not prove
historical Package closure, per-target dynamic grants, claims, journal commit, loader
process behavior or Guest Ready. At that stage, Entry still rejected a nonzero locator.

The Assembly writer's historical walk now branches on the journal kind. For a Selection
it verifies the original retention Ref ordering and exact Selection/configuration ObjectIds,
canonical bytes, StoreId and workspace before any Assembly write. A synthetic authenticated
RawStore regression starts with a committed Assembly, links a Selection Prepare/Committed pair
without changing AssemblyHead, then verifies NoChange and a later Assembly update on the
same journal. Missing retention Refs or damaged Selection/configuration bytes stop before
mutation. Ten dual-feature Host writer tests, OpenSpec strict validation, and the offline
`scriptos-rv64.json` library check pass; its dedicated 259 MiB target was cleaned. This historical check is
for stored facts; activation still requires the current checked Package/Assembly closure,
machine grant and Selection commit. At this historical-check stage, the initial Selection
writer and actual boot Entry consumer remained open.

## Initial Selection commit and Entry path

The original assembler now uses the same authenticated domain-4 journal for the machine-located
initial Selection. After the independently checked Assembly commit, the product wrapper binds
every parsed configuration to `RuntimeAssemblyOwner::check_initial_configuration_targets`.
It rereads both configurations, retains their exact bytes before the Selection Ref, then appends
Prepare and a Committed terminal. Selection does not change AssemblyHead; terminal journal Ref
CAS is the sole visibility point. A pending Selection Prepare lets the Assembly writer return
checked NoChange on reboot so the Selection writer can reuse its original token and finish.

Host RawStore model tests cover all ten durable reply-loss boundaries, including that
Assembly-first reboot step, terminal identity, NoChange, and the unchanged AssemblyHead.
The 44 dual-feature RawStore tests, no-verification and verification selector tests,
OpenSpec strict validation, and an RV64 `scriptos-assembler` compile-only check pass.
The RV64 check used a temporary non-running profile solely to type-check the target-gated
Entry; it is not an actual signed machine image or Guest run. The producer still emits an
absent locator, and it has not staged a real ordinary loader configuration or checked closure.
The management grant, read-only loader view, last-usable report and BP3 graph progression
remain open.
