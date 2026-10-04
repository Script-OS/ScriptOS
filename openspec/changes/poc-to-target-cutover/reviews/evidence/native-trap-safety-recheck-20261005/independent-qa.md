# Native trap safety publication QA

Result: **PASS**

Verified archive members: 728; original Git inputs: 571 (570 source snapshot records plus one target spec).
Inventory labels: 64 records, 60 unique `(revision,path)` keys; four selected-baseline duplicates are explicitly reconciled.
Host suites: 302 executions / 287 unique identities; all 302 passed; prior 54 identities are reported covered.
Compile-only fixtures: one raw safe call rejected with E0133; three controls compiled; fixture execution flag is `False`.
Formal caller builds: 10 RC0 commands; 12 archived ELF files (11 service roots plus contract probe). Profile generation, signing, QEMU and full formal gate remain false.
Report scope: 21 NT items; 26 Rust diff paths; source anchors `trap.rs:2093` and `memory.rs:178`.

This checker only read the published archive and sidecar files. It did not run archived programs, Cargo, tests, signing, or QEMU.
