//! The verify loop: what `draft`, `snapshot`, `prepare`, the agent's `ticket` tools, `check`, `publish`
//! and `settle` do. Each verb's public function is in [`crate::api`]; it calls the one here.
//!
//! - [`context`] — the batch, its configuration and its working files.
//! - [`ticket`] — a batch's ticket file, its rules, its estimate and its digest.
//! - [`decide`] — what a ticket's copy, or an item's re-estimate, would write.
//! - [`routes`], [`command`], [`template`] — routes, configured commands and templates.
//! - [`journal`] — what the receipt journal says.
//! - [`landing`] — which recorded writes `publish` resumes and `settle` closes out.
//! - [`relations`] — the batch's edges, held to the configured relations.
//! - [`candidates`] — each input's duplicate queries and ranked candidates.
//! - [`screen`] — the public boundary's screen of what the next `publish` would send.

pub mod candidates;
pub mod check;
pub mod command;
pub mod context;
pub mod decide;
pub mod draft;
pub mod hook;
pub mod journal;
pub mod landing;
pub mod prepare;
pub mod publish;
pub mod relations;
pub mod render;
pub mod reopen;
pub mod routes;
pub mod screen;
pub mod settle;
pub mod snapshot;
pub mod template;
pub mod ticket;
pub mod tools;
