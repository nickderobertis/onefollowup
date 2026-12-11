//! The boards a follow-up ticket may live on, and the groups they are groomed and answered in.
//!
//! **The listed boards** ([`Boards::listed`]) are what `groom prepare` and the comment pass
//! read: first the top-level `destination` and each kind's `destination`, in configuration
//! order, each followed by every board onetaskgraph's routes may send its items to; then each
//! source `ticket_sources` names; each source once, in that order.
//!
//! **Board groups** ([`Boards::board_group`]): each listed board the store declares
//! `visibility: private` is a group of its own, and every other board belongs to one shared
//! group. Nothing of a ticket in one group reaches a task, snapshot, fold, comment or reply
//! launch of another group, in either direction.
//!
//! **Shared boards** ([`Boards::is_shared`]): every listed board but the top-level
//! destination, where people keep work and workflow states of their own, so grooming acts
//! there only on the tickets onefollowup filed.

use std::collections::BTreeSet;

use crate::config::Config;
use crate::store::{Declared, Store, Visibility};

/// The group a board is groomed and answered in.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BoardGroup {
    /// Every board the store does not declare private.
    Shared,
    /// One board the store declares private, alone.
    Private(String),
}

impl BoardGroup {
    /// The group as a file name and a record spell it: `shared`, or `private-<board>`, the
    /// board's name with every character but a letter, a digit, `-` and `_` written `-`.
    #[must_use]
    pub fn key(&self) -> String {
        match self {
            Self::Shared => "shared".to_owned(),
            Self::Private(board) => {
                let safe: String = board
                    .chars()
                    .map(|one| {
                        if one.is_ascii_alphanumeric() || one == '-' || one == '_' {
                            one
                        } else {
                            '-'
                        }
                    })
                    .collect();
                format!("private-{safe}")
            }
        }
    }
}

/// Every destination source: the top-level one and each a kind names, each once, in
/// configuration order. Filing searches and copies to these.
#[must_use]
pub fn destinations(config: &Config) -> Vec<String> {
    let mut found = vec![config.destination.clone()];
    for kind in &config.kinds {
        let destination = kind
            .destination
            .clone()
            .unwrap_or_else(|| config.destination.clone());
        if !found.contains(&destination) {
            found.push(destination);
        }
    }
    found
}

/// The listed boards and which of them the store declares private.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Boards {
    destination: String,
    listed: Vec<String>,
    private: BTreeSet<String>,
}

impl Boards {
    fn new(
        config: &Config,
        reachable: impl Fn(&str) -> Vec<String>,
        visibility: impl Fn(&str) -> Option<Visibility>,
    ) -> Self {
        let mut listed: Vec<String> = Vec::new();
        let mut add = |source: String| {
            if !listed.contains(&source) {
                listed.push(source);
            }
        };
        for destination in destinations(config) {
            // The destination itself first, then each board its routes reach.
            add(destination.clone());
            for board in reachable(&destination) {
                add(board);
            }
        }
        for source in &config.ticket_sources {
            add(source.clone());
        }
        let private = listed
            .iter()
            .filter(|board| visibility(board) == Some(Visibility::Private))
            .cloned()
            .collect();
        Self {
            destination: config.destination.clone(),
            listed,
            private,
        }
    }

    /// The boards of `config`, by what `store` declares.
    #[must_use]
    pub fn of(config: &Config, store: &Store) -> Self {
        Self::new(
            config,
            |source| store.reachable(source),
            |source| store.declared_visibility(source),
        )
    }

    /// The boards of `config`, by what the store's configuration `declared` declares.
    #[must_use]
    pub fn declared(config: &Config, declared: &Declared) -> Self {
        Self::new(
            config,
            |source| declared.reachable(source),
            |source| declared.declared_visibility(source),
        )
    }

    /// Every listed board, in order.
    #[must_use]
    pub fn listed(&self) -> &[String] {
        &self.listed
    }

    /// The group `board` is groomed and answered in.
    #[must_use]
    pub fn board_group(&self, board: &str) -> BoardGroup {
        if self.private.contains(board) {
            BoardGroup::Private(board.to_owned())
        } else {
            BoardGroup::Shared
        }
    }

    /// The group of the board the qualified id `item` names.
    #[must_use]
    pub fn item_group(&self, item: &str) -> BoardGroup {
        self.board_group(source_of(item))
    }

    /// Every group a listed board is in, in the order the boards are listed, each once.
    #[must_use]
    pub fn groups(&self) -> Vec<BoardGroup> {
        let mut groups: Vec<BoardGroup> = Vec::new();
        for board in &self.listed {
            let group = self.board_group(board);
            if !groups.contains(&group) {
                groups.push(group);
            }
        }
        groups
    }

    /// Whether `board` is a shared board: listed, and not the top-level destination.
    #[must_use]
    pub fn is_shared(&self, board: &str) -> bool {
        board != self.destination && self.listed.iter().any(|one| one == board)
    }

    /// Whether `item` is a qualified id of a listed board.
    #[must_use]
    pub fn is_listed_item(&self, item: &str) -> bool {
        item.split_once(':').is_some_and(|(source, native)| {
            !native.is_empty() && self.listed.iter().any(|one| one == source)
        })
    }
}

/// The source a qualified id names, or the whole of it when it names none.
#[must_use]
pub fn source_of(item: &str) -> &str {
    item.split_once(':').map_or(item, |(source, _)| source)
}
