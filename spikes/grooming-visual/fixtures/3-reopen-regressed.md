Grooming batch `groom-20261211T090000000Z` reopened this ticket: it has regressed on the default branch of `github.com/example/sync-engine`.

Grooming batch `groom-20261204T090000000Z` closed it as fixed when the fix check for kind `flaky-test` answered `fixed` at `5a0e7c4`.

The same fix check now answers `not_fixed` at `8d41e07` on the default branch, with this evidence:

> `consume_batch` times out waiting on the prefetch channel, which `c71e5b0` shrank from 64 to 8.

onefollowup ran the check itself, once, and reopened the ticket on its answer, at high confidence.

<!-- orchestrator:follow-up-comment run="groom-20261211T090000000Z" kind="groom" verdict="regressed" -->
