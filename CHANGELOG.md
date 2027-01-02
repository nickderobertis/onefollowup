# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.33.1](https://github.com/nickderobertis/onefollowup/compare/v0.33.0...v0.33.1) - 2027-01-02

### Fixed

- *(verify)* read drafts recorded since a continuing pass's inputs were saved ([#210](https://github.com/nickderobertis/onefollowup/pull/210))

## [0.33.0](https://github.com/nickderobertis/onefollowup/compare/v0.32.0...v0.33.0) - 2027-01-01

### Performance

- *(verify)* [**breaking**] search the boards side by side, and check only the tickets a publish writes ([#206](https://github.com/nickderobertis/onefollowup/pull/206))

## [0.32.0](https://github.com/nickderobertis/onefollowup/compare/v0.31.0...v0.32.0) - 2027-01-01

### Added

- *(deps)* [**breaking**] tell a document by its title template through onetaskgraph 0.23.0 ([#204](https://github.com/nickderobertis/onefollowup/pull/204))

## [0.31.0](https://github.com/nickderobertis/onefollowup/compare/v0.30.0...v0.31.0) - 2026-12-27

### Added

- *(deps)* [**breaking**] read the plan store records of onetaskgraph 0.22.0 ([#196](https://github.com/nickderobertis/onefollowup/pull/196))

## [0.30.0](https://github.com/nickderobertis/onefollowup/compare/v0.29.0...v0.30.0) - 2026-12-24

### Added

- *(check)* [**breaking**] exit 1 on any unsound batch and show the answers' shape in the task ([#190](https://github.com/nickderobertis/onefollowup/pull/190))

## [0.29.0](https://github.com/nickderobertis/onefollowup/compare/v0.28.0...v0.29.0) - 2026-12-24

### Added

- *(groom)* reopen tickets grooming did not close, under groom.reopen_ungroomed ([#186](https://github.com/nickderobertis/onefollowup/pull/186))

## [0.28.0](https://github.com/nickderobertis/onefollowup/compare/v0.27.1...v0.28.0) - 2026-12-23

### Added

- *(groom)* [**breaking**] expire follow-up tickets with no recent evidence and reopen them when evidence lands ([#183](https://github.com/nickderobertis/onefollowup/pull/183))

## [0.27.1](https://github.com/nickderobertis/onefollowup/compare/v0.27.0...v0.27.1) - 2026-12-23

### Fixed

- *(verify)* settle a delivered ticket copy under the source identity it was saved as ([#181](https://github.com/nickderobertis/onefollowup/pull/181))

## [0.27.0](https://github.com/nickderobertis/onefollowup/compare/v0.26.0...v0.27.0) - 2026-12-23

### Added

- *(tickets)* carry images a ticket shows as uploaded assets ([#176](https://github.com/nickderobertis/onefollowup/pull/176))

## [0.26.0](https://github.com/nickderobertis/onefollowup/compare/v0.25.0...v0.26.0) - 2026-12-21

### Added

- *(usage)* label the follow-up loop's GitHub calls with its verb and run ([#171](https://github.com/nickderobertis/onefollowup/pull/171))

## [0.25.0](https://github.com/nickderobertis/onefollowup/compare/v0.24.0...v0.25.0) - 2026-12-21

### Added

- *(deps)* [**breaking**] link the onetaskgraph release whose Linear source keeps plans in single issues ([#170](https://github.com/nickderobertis/onefollowup/pull/170))

## [0.24.0](https://github.com/nickderobertis/onefollowup/compare/v0.23.0...v0.24.0) - 2026-12-13

### Added

- *(domain)* screen a sealed draft through the domain ONEPIPELINE_SEALED_CONFIG declares ([#163](https://github.com/nickderobertis/onefollowup/pull/163))

## [0.23.0](https://github.com/nickderobertis/onefollowup/compare/v0.22.0...v0.23.0) - 2026-12-12

### Added

- *(groom)* [**breaking**] groom by ticket kind, settle tickets on a kind's fix check, reopen regressions, post new evidence once ([#154](https://github.com/nickderobertis/onefollowup/pull/154))

### Fixed

- *(domain)* send a draft to the domain export in the input shape the oneharness CLI defines ([#159](https://github.com/nickderobertis/onefollowup/pull/159))

## [0.22.0](https://github.com/nickderobertis/onefollowup/compare/v0.21.0...v0.22.0) - 2026-12-11

### Added

- *(groom)* [**breaking**] add a host selection hook, re-check causes whose symptoms all closed, and write plan.md ([#153](https://github.com/nickderobertis/onefollowup/pull/153))
- *(groom)* [**breaking**] groom and answer every board a follow-up ticket may live on, keeping each private board's text to itself ([#152](https://github.com/nickderobertis/onefollowup/pull/152))

## [0.21.0](https://github.com/nickderobertis/onefollowup/compare/v0.20.0...v0.21.0) - 2026-12-11

### Added

- *(verify)* [**breaking**] let an input stay unsettled across passes and gain root causes it was not filed with ([#150](https://github.com/nickderobertis/onefollowup/pull/150))

## [0.20.0](https://github.com/nickderobertis/onefollowup/compare/v0.19.2...v0.20.0) - 2026-12-10

### Added

- *(publish)* post evidence comments on any host's item, every other write held to its owner ([#144](https://github.com/nickderobertis/onefollowup/pull/144))

## [0.19.2](https://github.com/nickderobertis/onefollowup/compare/v0.19.1...v0.19.2) - 2026-12-10

### Fixed

- *(deps)* link the onetaskgraph release whose project-scoped Linear source takes routed follow-up tickets ([#141](https://github.com/nickderobertis/onefollowup/pull/141))

## [0.19.1](https://github.com/nickderobertis/onefollowup/compare/v0.19.0...v0.19.1) - 2026-12-08

### Fixed

- *(publish)* isolate a refused copy to the landing source that refused it ([#134](https://github.com/nickderobertis/onefollowup/pull/134))

## [0.19.0](https://github.com/nickderobertis/onefollowup/compare/v0.18.0...v0.19.0) - 2026-12-08

### Added

- *(draft)* hold a sealed author's draft to its domain's follow-up export checks ([#131](https://github.com/nickderobertis/onefollowup/pull/131))

## [0.18.0](https://github.com/nickderobertis/onefollowup/compare/v0.17.0...v0.18.0) - 2026-12-04

### Added

- *(comments)* [**breaking**] own each ticket by its board Host and Owning runs fields, and name every unanswered person's comment ([#119](https://github.com/nickderobertis/onefollowup/pull/119))

## [0.17.0](https://github.com/nickderobertis/onefollowup/compare/v0.16.0...v0.17.0) - 2026-11-30

### Added

- *(publish)* [**breaking**] file each ticket where it routes, send only what the destination admits, and catch private text at check ([#116](https://github.com/nickderobertis/onefollowup/pull/116))

## [0.16.0](https://github.com/nickderobertis/onefollowup/compare/v0.15.2...v0.16.0) - 2026-11-29

### Added

- *(publish)* [**breaking**] send a batch's unsent writes on its next publish, and refuse to settle while any stays unsent ([#112](https://github.com/nickderobertis/onefollowup/pull/112))

## [0.15.2](https://github.com/nickderobertis/onefollowup/compare/v0.15.1...v0.15.2) - 2026-11-29

### Fixed

- *(governor)* say again that a hold is still waiting once it outlives its announced resume time ([#110](https://github.com/nickderobertis/onefollowup/pull/110))

## [0.15.1](https://github.com/nickderobertis/onefollowup/compare/v0.15.0...v0.15.1) - 2026-11-28

### Fixed

- *(governor)* count as others' burn only what they spent in one window, so publish stops waiting on a full allowance ([#105](https://github.com/nickderobertis/onefollowup/pull/105))

## [0.15.0](https://github.com/nickderobertis/onefollowup/compare/v0.14.1...v0.15.0) - 2026-11-28

### Added

- *(prepare)* spend, count and wait for only prepare's own duplicate search on the real board ([#100](https://github.com/nickderobertis/onefollowup/pull/100))

## [0.14.1](https://github.com/nickderobertis/onefollowup/compare/v0.14.0...v0.14.1) - 2026-11-28

### Fixed

- *(deps)* link onetaskgraph 0.17.2, the release carrying nested Linear collapsible sections ([#97](https://github.com/nickderobertis/onefollowup/pull/97))

## [0.14.0](https://github.com/nickderobertis/onefollowup/compare/v0.13.4...v0.14.0) - 2026-11-27

### Added

- *(prepare)* search each draft where its ticket lands, stop at the hits kept, show progress, never hold a call forever ([#95](https://github.com/nickderobertis/onefollowup/pull/95))
- *(status)* [**breaking**] link the store that converts every details block and adds in-review, and give in-review a status role ([#91](https://github.com/nickderobertis/onefollowup/pull/91))

## [0.13.4](https://github.com/nickderobertis/onefollowup/compare/v0.13.3...v0.13.4) - 2026-11-23

### Fixed

- locate the built binary from the test executable and build it in the e2e target ([#80](https://github.com/nickderobertis/onefollowup/pull/80))

## [0.13.3](https://github.com/nickderobertis/onefollowup/compare/v0.13.2...v0.13.3) - 2026-11-23

### Fixed

- give every cleared child environment SystemRoot so the host-governor journeys pass on Windows ([#77](https://github.com/nickderobertis/onefollowup/pull/77))

## [0.13.2](https://github.com/nickderobertis/onefollowup/compare/v0.13.1...v0.13.2) - 2026-11-22

### Fixed

- verify each groomed repository at its own default branch ([#74](https://github.com/nickderobertis/onefollowup/pull/74))

## [0.13.1](https://github.com/nickderobertis/onefollowup/compare/v0.13.0...v0.13.1) - 2026-11-22

### Fixed

- make onefollowup main pass lint, budgets and Windows CI after the content-write caps ([#71](https://github.com/nickderobertis/onefollowup/pull/71))
- make onefollowup's groom and comment-answer journeys pass on Windows ([#65](https://github.com/nickderobertis/onefollowup/pull/65))

## [0.13.0](https://github.com/nickderobertis/onefollowup/compare/v0.12.0...v0.13.0) - 2026-11-22

### Added

- cap content-creating writes and share the quota governor's state across every onefollowup process on a host ([#68](https://github.com/nickderobertis/onefollowup/pull/68))

## [0.12.0](https://github.com/nickderobertis/onefollowup/compare/v0.11.1...v0.12.0) - 2026-11-22

### Added

- pace every destination call under an adaptive GitHub quota governor ([#66](https://github.com/nickderobertis/onefollowup/pull/66))

## [0.11.1](https://github.com/nickderobertis/onefollowup/compare/v0.11.0...v0.11.1) - 2026-11-22

### Fixed

- make onefollowup lint, macOS and Windows CI jobs pass so every check can be required ([#62](https://github.com/nickderobertis/onefollowup/pull/62))

## [0.11.0](https://github.com/nickderobertis/onefollowup/compare/v0.10.0...v0.11.0) - 2026-11-22

### Added

- groom a destination's open tickets with a verify, check and publish verb ([#58](https://github.com/nickderobertis/onefollowup/pull/58))

## [0.10.0](https://github.com/nickderobertis/onefollowup/compare/v0.9.3...v0.10.0) - 2026-11-22

### Added

- prepare and check a grooming batch of a destination's open tickets ([#56](https://github.com/nickderobertis/onefollowup/pull/56))

## [0.9.3](https://github.com/nickderobertis/onefollowup/compare/v0.9.2...v0.9.3) - 2026-11-22

### Fixed

- find a differently worded duplicate when a follow-up ticket is filed ([#54](https://github.com/nickderobertis/onefollowup/pull/54))

## [0.9.2](https://github.com/nickderobertis/onefollowup/compare/v0.9.1...v0.9.2) - 2026-11-21

### Fixed

- *(deps)* link onetaskgraph 0.14.20 ([#47](https://github.com/nickderobertis/onefollowup/pull/47))

## [0.9.1](https://github.com/nickderobertis/onefollowup/compare/v0.9.0...v0.9.1) - 2026-11-20

### Fixed

- *(deps)* link onetaskgraph 0.14.19 ([#43](https://github.com/nickderobertis/onefollowup/pull/43))

## [0.9.0](https://github.com/nickderobertis/onefollowup/compare/v0.8.1...v0.9.0) - 2026-11-20

### Added

- *(comments)* answer every gathered batch through a configured launch command, linking the new plan store ([#41](https://github.com/nickderobertis/onefollowup/pull/41))

## [0.8.1](https://github.com/nickderobertis/onefollowup/compare/v0.8.0...v0.8.1) - 2026-11-19

### Fixed

- *(deps)* link onetaskgraph 0.14.17 ([#39](https://github.com/nickderobertis/onefollowup/pull/39))

## [0.8.0](https://github.com/nickderobertis/onefollowup/compare/v0.7.0...v0.8.0) - 2026-11-16

### Added

- snapshot a batch's inputs and say when it holds nothing to verify ([#27](https://github.com/nickderobertis/onefollowup/pull/27))

## [0.7.0](https://github.com/nickderobertis/onefollowup/compare/v0.6.0...v0.7.0) - 2026-11-16

### Added

- [**breaking**] default follow-up tickets to board fields, collapsed parts and one-unit fixes, priority read from the record ([#25](https://github.com/nickderobertis/onefollowup/pull/25))

## [0.6.0](https://github.com/nickderobertis/onefollowup/compare/v0.5.0...v0.6.0) - 2026-11-16

### Added

- [**breaking**] render follow-up tickets and comments through configurable templates that all see the same ticket data ([#23](https://github.com/nickderobertis/onefollowup/pull/23))

## [0.5.0](https://github.com/nickderobertis/onefollowup/compare/v0.4.0...v0.5.0) - 2026-11-14

### Added

- file private drafts and hand settled-batch hooks a context file ([#16](https://github.com/nickderobertis/onefollowup/pull/16))

## [0.4.0](https://github.com/nickderobertis/onefollowup/compare/v0.3.0...v0.4.0) - 2026-11-12

### Added

- answer people's comments on a batch's tickets ([#11](https://github.com/nickderobertis/onefollowup/pull/11))

## [0.3.0](https://github.com/nickderobertis/onefollowup/compare/v0.2.0...v0.3.0) - 2026-11-12

### Added

- relate and assign follow-up tickets and prove the worked configurations ([#9](https://github.com/nickderobertis/onefollowup/pull/9))

## [0.2.0](https://github.com/nickderobertis/onefollowup/compare/v0.1.0...v0.2.0) - 2026-11-11

### Added

- verify a batch's drafts into tickets on any plan-store destination ([#7](https://github.com/nickderobertis/onefollowup/pull/7))

## [0.1.0](https://github.com/nickderobertis/onefollowup/releases/tag/v0.1.0) - 2026-11-11

### Added

- bootstrap onefollowup with its command surface, configuration and record formats ([#5](https://github.com/nickderobertis/onefollowup/pull/5))
