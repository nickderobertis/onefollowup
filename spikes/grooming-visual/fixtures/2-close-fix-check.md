Grooming batch `groom-20261211T090000000Z` closed this ticket as fixed on the default branch of `github.com/example/web-app`, on the answer of the fix check this repository configures for kind `flaky-test`.

The fix check answered `fixed` at `b52d6f3` on the default branch, with this evidence:

> `checkout redirects to the receipt page` no longer waits on a fixed 2 s timeout; since `c0a19e2` it waits for the `receipt-ready` event, and the check found the test stable.

onefollowup ran the check itself, once, and closed the ticket on its answer, at high confidence.

<!-- orchestrator:follow-up-comment run="groom-20261211T090000000Z" kind="groom" verdict="fixed" -->
