Grooming batch `groom-20261211T090000000Z` kept this ticket open with new evidence that it still applies on the default branch of `github.com/example/api-gateway`:

`91fd3a8` added a second retry path in `forward_with_backoff` that also calls `Quota::charge`, so a request retried three times now costs four units.

Verified at `91fd3a8` against `src/limits.rs`, at high confidence.

<!-- orchestrator:follow-up-comment run="groom-20261211T090000000Z" kind="groom" verdict="new-evidence" -->
