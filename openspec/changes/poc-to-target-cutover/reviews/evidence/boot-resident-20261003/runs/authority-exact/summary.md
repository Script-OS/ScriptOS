# Added exact lifecycle/fault/VM coverage

Eight exact tests were physically confirmed at the recorded declaration lines in `pre-run.json`, then each was invoked once with `--exact --test-threads=1`, features `formal-c3,c4-memory-import`, `RUST_MIN_STACK=67108864`, and the existing dedicated Cargo target. All eight commands returned RC 0; each stdout contains exactly its intended fully qualified test, `1 passed; 0 failed; 0 ignored`, with 1091 filtered out. Raw command metadata and stdout/stderr are preserved in numbered files; `parsed-results.json` was derived from the original stdout.

Together with the prior two commands in the parent evidence directory, this is 10 Cargo commands and 25 unique passed tests (15 gateway + 2 materializer budget + 8 lifecycle/fault/VM). The earlier 17-test files were not overwritten or rerun. The shared target remains intentionally present for the isolated follow-on experiment; current `du -sk`/disk readings are reported to root separately.
