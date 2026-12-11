Grooming batch `groom-20261211T090000000Z` re-checked this ticket because every symptom linked to it has closed:

- [Worker logs "lease lost" during deploys](https://github.com/example/sync-engine/issues/366) (`example/sync-engine#366`), closed as fixed by `groom-20261204T090000000Z`
- [Two workers process the same partition after a restart](https://github.com/example/sync-engine/issues/379) (`example/sync-engine#379`), closed as fixed by `groom-20261204T090000000Z`

It closed this ticket as fixed on the default branch of `github.com/example/sync-engine` by `e02d9a4`.

`Worker::shutdown` now awaits the renewal task before releasing its lease, so a renewal can no longer land on a lease another worker holds.

Verified at `8d41e07` against `src/lease.rs`, at high confidence.

<!-- orchestrator:follow-up-comment run="groom-20261211T090000000Z" kind="groom" verdict="fixed" -->
