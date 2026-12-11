# Grooming visual spike (throwaway, never lands)

Mock images of what grooming will show a person: `plan.md` and four new grooming comments.
Every image is rendered from hand-written fixture Markdown in `fixtures/`, not from onefollowup.

Re-capture every image into `images/`:

    cd spikes/grooming-visual && bun install && node capture.mjs

Name images (`node capture.mjs plan-md.png`) to re-capture only those.
