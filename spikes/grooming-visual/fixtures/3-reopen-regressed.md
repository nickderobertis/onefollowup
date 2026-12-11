Grooming batch `groom-20261211T090000000Z` reopened this ticket: it has regressed on the default branch of `github.com/example/sync-engine`.

Grooming batch `groom-20261204T090000000Z` closed it as fixed by measurement at `5a0e7c4` (200 passes in 200 runs).

All 14 failures time out in `consume_batch` waiting on the prefetch channel, which `c71e5b0` shrank from 64 to 8.

Measured at `8d41e07` on the default branch: **200 runs, 186 passes**, below the pass bar for kind `flaky-test` of at least 199 passes in 200 runs. onefollowup ran the measurement itself, with the command this repository configures for the kind, at high confidence.

<!-- orchestrator:follow-up-comment run="groom-20261211T090000000Z" kind="groom" verdict="regressed" -->
