# Grooming pass `groom-20261211T090000000Z`

Checked on 2026-12-11 at 09:00 UTC over two boards:
[`team-followups`](https://github.com/orgs/example/projects/3) and
[`ops-followups`](https://github.com/orgs/example/projects/7).
42 open tickets read and 12 selected; the 10 below have something to do, and the other 32 are kept with nothing new.

`groom publish --batch groom-20261211T090000000Z` sends exactly this plan.

| What publish does | Tickets |
| --- | --- |
| Close as fixed | 3 |
| Close as obsolete | 1 |
| Fold a duplicate into its survivor | 1 |
| Link a symptom to its cause | 1 |
| Reopen as regressed | 1 |
| Post new evidence on a kept ticket | 1 |
| Leave for a person | 1 |
| Unresolved | 1 |

## Close as fixed

### [Sync retries give up after the first 503](https://github.com/example/sync-engine/issues/412)

- **Ticket:** `example/sync-engine#412` · **Board:** `team-followups` · **Kind:** `bug`
- **Verdict:** fixed, by commit · **Confidence:** high
- **Decided by:** `3f9c2a1` on the default branch of `github.com/example/sync-engine`, verified at `8d41e07` against `src/retry.rs`
- **Evidence:** `RetryPolicy::next_delay` now returns a delay for every 5xx status up to `max_attempts`; before `3f9c2a1` it returned `None` after the first 503.

### [Checkout redirect e2e test fails about one run in ten](https://github.com/example/web-app/issues/88)

- **Ticket:** `example/web-app#88` · **Board:** `team-followups` · **Kind:** `flaky-test`
- **Verdict:** fixed, by measurement · **Confidence:** high
- **Measured at:** `b52d6f3` on the default branch of `github.com/example/web-app`
- **Runs:** 200 · **Passes:** 200 · **Pass bar for `flaky-test`:** at least 199 passes in 200 runs
- **Evidence:** `checkout redirects to the receipt page` waited on a fixed 2 s timeout; it now waits for the `receipt-ready` event, and onefollowup's 200 runs of it all passed.

### [Lease renewals race worker shutdown](https://github.com/example/sync-engine/issues/350)

- **Ticket:** `example/sync-engine#350` · **Board:** `team-followups` · **Kind:** `root-cause`
- **Selected because every symptom linked to it closed:** [`example/sync-engine#366`](https://github.com/example/sync-engine/issues/366) (closed in `groom-20261204T090000000Z`) and [`example/sync-engine#379`](https://github.com/example/sync-engine/issues/379) (closed in `groom-20261204T090000000Z`)
- **Verdict:** fixed, by commit · **Confidence:** high
- **Decided by:** `e02d9a4` on the default branch of `github.com/example/sync-engine`, verified at `8d41e07` against `src/lease.rs`
- **Evidence:** `Worker::shutdown` now awaits the renewal task before releasing its lease, so a renewal can no longer land on a lease another worker holds.

## Close as obsolete

### [CSV export truncates column headers over 64 characters](https://github.com/example/reports/issues/57)

- **Ticket:** `example/reports#57` · **Board:** `ops-followups` · **Kind:** `bug`
- **Verdict:** obsolete · **Confidence:** high
- **Decided by:** `a4e1f90` on the default branch of `github.com/example/reports`, verified at `0c93b2e`
- **Evidence:** `a4e1f90` removed the CSV exporter; reports now export only as Parquet, which has no header length limit.

## Fold a duplicate into its survivor

### [Webhook deliveries retried twice on timeout](https://github.com/example/sync-engine/issues/430) → [Webhook retry loop ignores the idempotency key](https://github.com/example/sync-engine/issues/398)

- **Ticket:** `example/sync-engine#430`, folded into `example/sync-engine#398` · **Board:** `team-followups` · **Kind:** `bug`, both
- **Verdict:** duplicate · **Confidence:** high
- **Shared root cause:** `deliver_webhook` builds a new idempotency key on every attempt.
- **Evidence:** both tickets show a second delivery carrying a different `Idempotency-Key` header after a timeout; #398 survives as the older ticket with more evidence paths.

## Link a symptom to its cause

### [Login page shows a stale session after a password reset](https://github.com/example/web-app/issues/95) → [Session cache entries outlive their invalidation](https://github.com/example/session-store/issues/21)

- **Ticket:** `example/web-app#95` (`bug`, `team-followups`), linked to `example/session-store#21` (`root-cause`, `ops-followups`)
- **Verdict:** symptom of a cause · **Confidence:** medium
- **Evidence:** the reset handler invalidates the session in the store, but the web app's read-through cache keeps serving it for its 300 s TTL. Both stay open: a symptom is linked to its cause, never folded into it.

## Reopen as regressed

### [Queue consumer test times out under load](https://github.com/example/sync-engine/issues/371)

- **Ticket:** `example/sync-engine#371` · **Board:** `team-followups` · **Kind:** `flaky-test`
- **Closed by grooming in:** `groom-20261204T090000000Z`, as fixed by measurement at `5a0e7c4` (200 passes in 200 runs)
- **Verdict:** regressed · **Confidence:** high
- **Measured at:** `8d41e07` on the default branch of `github.com/example/sync-engine`
- **Runs:** 200 · **Passes:** 186 · **Pass bar for `flaky-test`:** at least 199 passes in 200 runs
- **Evidence:** all 14 failures time out in `consume_batch` waiting on the prefetch channel, which `c71e5b0` shrank from 64 to 8.

## Post new evidence on a kept ticket

### [Rate limiter counts retries against the caller's quota](https://github.com/example/api-gateway/issues/144)

- **Ticket:** `example/api-gateway#144` · **Board:** `ops-followups` · **Kind:** `bug`
- **Verdict:** keep, with new evidence · **Confidence:** high
- **Verified at:** `91fd3a8` against `src/limits.rs`
- **New evidence:** `91fd3a8` added a second retry path in `forward_with_backoff` that also calls `Quota::charge`, so a request retried three times now costs four units.

## Left for a person

### [Retry budget configuration is undocumented](https://github.com/example/api-gateway/issues/150)

- **Ticket:** `example/api-gateway#150` · **Board:** `ops-followups` · **Kind:** `docs`
- **Verdict:** fixed, by commit `7be2d10` · **Confidence:** high
- **Why it is left:** it is In Progress, and grooming never closes a claimed ticket. Whoever holds it can close it.
- **Evidence:** `docs/retry-budget.md` now documents every `retry_budget.*` key.

## Unresolved

### [Nightly backup integration test fails intermittently](https://github.com/example/ops-tools/issues/12)

- **Ticket:** `example/ops-tools#12` · **Board:** `ops-followups` · **Kind:** `flaky-test`
- **Verdict:** unresolved · **Confidence:** none, because the measurement could not run
- **Why:** the measurement for `flaky-test` could not run at `4d2f9e1`: its command exited 1 before the first run (`fixture database unavailable`). Kept open; the next pass selects it again.
