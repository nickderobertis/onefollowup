Grooming batch `groom-20261211T090000000Z` closed this ticket as fixed on the default branch of `github.com/example/web-app`, by measurement.

`checkout redirects to the receipt page` waited on a fixed 2 s timeout; it now waits for the `receipt-ready` event.

Measured at `b52d6f3` on the default branch: **200 runs, 200 passes**. The pass bar for kind `flaky-test` is at least 199 passes in 200 runs. onefollowup ran the measurement itself, with the command this repository configures for the kind, at high confidence.

<!-- orchestrator:follow-up-comment run="groom-20261211T090000000Z" kind="groom" verdict="fixed" -->
