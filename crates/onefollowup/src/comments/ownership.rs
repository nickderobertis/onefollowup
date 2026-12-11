//! Who owns a ticket, read from the board: its **Host** field — the board field projecting the
//! record's `host` — names the host that answers and writes it, and the last line of its
//! **Owning runs** field — projecting the record's `owning_runs` — names the batch that answers
//! its comments. Where the destination projects no field at a location, the stored record's
//! value there stands in for it, with the same meaning. No local receipt, batch state or
//! drafts-source copy is read, so any clone on any host reads the same owner.
//!
//! A field a person edited differs from the stored record until this host writes the item: the
//! field's value is then the person's edit, and every write carries it into the record
//! ([`Board::carried`]), so onetaskgraph's projection writes back the same text and no write
//! sends the record's old value to the field. An item whose Host field names this host while
//! its record's `host` names another is **under takeover** ([`Board::takeover`]): reassigned
//! here by a person, and not yet written by this host.

use serde_json::Value;

use crate::store::{ListedTask, ProjectedField};

/// The record key the Host field projects, under the record's metadata key.
pub const HOST: &str = "host";
/// The record key the Owning runs field projects.
pub const OWNING_RUNS: &str = "owning_runs";

/// The ticket's board fields and record, as one listing read them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Board {
    /// The host the Host field names — the record's `host` where no field projects it — or
    /// `None` when it names none.
    pub host: Option<String>,
    /// The record's own `host`.
    pub record_host: Option<String>,
    /// The record's own `owning_runs`.
    pub record_runs: Vec<String>,
    /// The Owning runs field as it shows, when a field projects it.
    pub runs_field: Option<RunsField>,
    /// The record's root cause.
    pub root_cause: Option<String>,
}

/// The Owning runs field as a listing read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunsField {
    /// Each batch it shows, one per line, the shortening line left out.
    pub lines: Vec<String>,
    /// Whether it ends in the projection's "… N more lines" line: the value was longer than
    /// the field holds.
    pub shortened: bool,
}

/// The batch owning a ticket, or why none does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Owner {
    /// The batch its Owning runs field names last.
    Batch(String),
    /// Why no batch owns it: the comment is unanswered for this reason.
    Unowned(String),
}

/// The lines a field's text shows, blank lines and surrounding space dropped.
fn lines(text: Option<&str>) -> Vec<String> {
    text.unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The record's string list at `key`.
fn strings(record: &Value, key: &str) -> Vec<String> {
    record
        .get(key)
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

impl Board {
    /// Read `task`'s board fields and record, its record under `record_key`.
    #[must_use]
    pub fn of(task: &ListedTask, record_key: &str) -> Self {
        let record = task
            .task
            .metadata
            .get(record_key)
            .cloned()
            .unwrap_or(Value::Null);
        let record_host = record.get(HOST).and_then(Value::as_str).map(str::to_owned);
        let host = match task.field(record_key, &[HOST]) {
            Some(field) => field
                .text
                .as_deref()
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .map(str::to_owned),
            None => record_host.clone(),
        };
        let runs_field = task
            .field(record_key, &[OWNING_RUNS])
            .map(|field: &ProjectedField| {
                let mut shown = lines(field.text.as_deref());
                if field.shortened {
                    shown.pop();
                }
                RunsField {
                    lines: shown,
                    shortened: field.shortened,
                }
            });
        Self {
            host,
            record_host,
            record_runs: strings(&record, OWNING_RUNS),
            runs_field,
            root_cause: record
                .get("root_cause")
                .and_then(Value::as_str)
                .map(str::to_owned),
        }
    }

    /// Whether the Host field names `host`.
    #[must_use]
    pub fn hosted_by(&self, host: &str) -> bool {
        self.host.as_deref() == Some(host)
    }

    /// Whether the item is reassigned to `host` and not yet taken over: its Host field names
    /// `host` while its record's `host` names another.
    #[must_use]
    pub fn takeover(&self, host: &str) -> bool {
        self.hosted_by(host) && self.record_host.as_deref() != Some(host)
    }

    /// The batches the Owning runs field names, in order, when they can be told: the field's
    /// lines, or — shortened — the record's list where it begins with the lines the field
    /// shows. `Err` names why they cannot.
    ///
    /// # Errors
    ///
    /// A shortened field the record's list does not begin with.
    pub fn runs(&self) -> Result<Vec<String>, String> {
        match &self.runs_field {
            None => Ok(self.record_runs.clone()),
            Some(field) if !field.shortened => Ok(field.lines.clone()),
            Some(field) if self.record_runs.starts_with(&field.lines) => {
                Ok(self.record_runs.clone())
            }
            Some(_) => Err("Owning runs field shortened and disagrees with the record".to_owned()),
        }
    }

    /// The batch owning the ticket: the last batch its Owning runs field names, admitted by
    /// `admits` (the configured `batch_id_pattern`).
    #[must_use]
    pub fn owner(&self, admits: impl Fn(&str) -> bool) -> Owner {
        let runs = match self.runs() {
            Ok(runs) => runs,
            Err(why) => return Owner::Unowned(why),
        };
        let Some(last) = runs.last() else {
            return Owner::Unowned(if self.runs_field.is_some() {
                "Owning runs field is empty, so no batch owns the ticket".to_owned()
            } else {
                "the record names no owning run, so no batch owns the ticket".to_owned()
            });
        };
        if !admits(last) {
            return Owner::Unowned(format!(
                "Owning runs field names `{last}` last, which is no batch id `batch_id_pattern` admits"
            ));
        }
        Owner::Batch(last.clone())
    }

    /// `record` with the person's field edits carried into it: the Host field's host and the
    /// Owning runs field's batches, line by line, where a field projects each and differs from
    /// the record — so onetaskgraph's projection writes back the text the field holds.
    ///
    /// # Errors
    ///
    /// A shortened Owning runs field that disagrees with the record, which no write may carry
    /// or send the record's old value over.
    pub fn carried(&self, record: &Value) -> Result<Value, String> {
        let mut record = record.clone();
        let Value::Object(map) = &mut record else {
            return Ok(record);
        };
        if let Some(host) = &self.host
            && self.record_host.as_ref() != Some(host)
        {
            map.insert(HOST.to_owned(), Value::from(host.clone()));
        }
        if self.runs_field.is_some() {
            let runs = self.runs()?;
            if runs != strings(&Value::Object(map.clone()), OWNING_RUNS) && !runs.is_empty() {
                map.insert(
                    OWNING_RUNS.to_owned(),
                    Value::Array(runs.into_iter().map(Value::from).collect()),
                );
            }
        }
        Ok(record)
    }

    /// The owning batches a write whose record names `written` sends: the Owning runs field's
    /// batches as a person left them, then each batch `written` adds over the stored record's
    /// list — so a publish appending its batch keeps the person's edit and its own addition.
    /// With no field projecting it, `written` as it is.
    ///
    /// # Errors
    ///
    /// A shortened Owning runs field that disagrees with the record.
    pub fn carried_runs(&self, written: &[String]) -> Result<Vec<String>, String> {
        if self.runs_field.is_none() {
            return Ok(written.to_vec());
        }
        let mut runs = self.runs()?;
        for added in written.iter().filter(|one| !self.record_runs.contains(one)) {
            if !runs.contains(added) {
                runs.push(added.clone());
            }
        }
        Ok(runs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{ItemStatus, StoreItem};
    use serde_json::json;

    const KEY: &str = "orchestrator.follow-up";

    fn listed(record: &Value, fields: &[(&str, Option<&str>, bool)]) -> ListedTask {
        let task = StoreItem {
            id: "followups:1".to_owned(),
            title: "t".to_owned(),
            content: String::new(),
            status: ItemStatus {
                category: "backlog".to_owned(),
                name: "Backlog".to_owned(),
            },
            priority: "none".to_owned(),
            labels: Vec::new(),
            version: None,
            url: None,
            metadata: [(KEY.to_owned(), record.clone())].into_iter().collect(),
            project: None,
            path: None,
            repositories: Vec::new(),
            created_at: None,
            updated_at: None,
        };
        ListedTask {
            item: task.id.clone(),
            task,
            projected: fields
                .iter()
                .map(|(path, text, shortened)| ProjectedField {
                    key: KEY.to_owned(),
                    path: vec![(*path).to_owned()],
                    text: text.map(str::to_owned),
                    shortened: *shortened,
                })
                .collect(),
        }
    }

    fn any(_: &str) -> bool {
        true
    }

    #[test]
    fn the_owner_is_the_last_line_of_the_owning_runs_field_else_the_records_last_entry() {
        let record = json!({"host": "a", "owning_runs": ["b1", "b2"], "root_cause": "rc"});
        let unprojected = Board::of(&listed(&record, &[]), KEY);
        assert_eq!(unprojected.owner(any), Owner::Batch("b2".to_owned()));
        assert_eq!(unprojected.root_cause.as_deref(), Some("rc"));
        let edited = Board::of(
            &listed(&record, &[("owning_runs", Some("b1\nb3\n"), false)]),
            KEY,
        );
        assert_eq!(edited.owner(any), Owner::Batch("b3".to_owned()));
        assert_eq!(
            edited.carried(&record).expect("carried")["owning_runs"],
            json!(["b1", "b3"])
        );
        let appended = ["b1".to_owned(), "b2".to_owned(), "b4".to_owned()];
        assert_eq!(
            edited.carried_runs(&appended).expect("carried"),
            ["b1", "b3", "b4"]
        );
        assert_eq!(
            unprojected.carried_runs(&appended).expect("carried"),
            appended
        );
    }

    #[test]
    fn a_shortened_field_owns_only_where_the_record_begins_with_what_it_shows() {
        let record = json!({"host": "a", "owning_runs": ["b1", "b2", "b3"]});
        let agrees = Board::of(
            &listed(
                &record,
                &[(
                    "owning_runs",
                    Some("b1\n… 2 more lines in this item's metadata"),
                    true,
                )],
            ),
            KEY,
        );
        assert_eq!(agrees.owner(any), Owner::Batch("b3".to_owned()));
        let disagrees = Board::of(
            &listed(
                &record,
                &[(
                    "owning_runs",
                    Some("bx\n… 2 more lines in this item's metadata"),
                    true,
                )],
            ),
            KEY,
        );
        assert_eq!(
            disagrees.owner(any),
            Owner::Unowned("Owning runs field shortened and disagrees with the record".to_owned())
        );
        assert!(disagrees.carried(&record).is_err());
    }

    #[test]
    fn an_empty_or_inadmissible_field_owns_nothing() {
        let record = json!({"host": "a", "owning_runs": ["b1"]});
        let empty = Board::of(&listed(&record, &[("owning_runs", None, false)]), KEY);
        assert!(matches!(empty.owner(any), Owner::Unowned(why) if why.contains("empty")));
        let none = Board::of(&listed(&json!({"host": "a"}), &[]), KEY);
        assert!(matches!(none.owner(any), Owner::Unowned(why) if why.contains("no owning run")));
        let refused = Board::of(&listed(&record, &[]), KEY);
        assert!(
            matches!(refused.owner(|_| false), Owner::Unowned(why) if why.contains("batch_id_pattern"))
        );
    }

    #[test]
    fn a_host_field_naming_this_host_over_a_record_naming_another_is_a_takeover() {
        let record = json!({"host": "old", "owning_runs": ["b1"]});
        let moved = Board::of(&listed(&record, &[("host", Some("new"), false)]), KEY);
        assert!(moved.takeover("new"));
        assert!(!moved.takeover("old"));
        assert!(!moved.hosted_by("old"));
        assert_eq!(
            moved.carried(&record).expect("carried")["host"],
            json!("new")
        );
        let agreeing = Board::of(&listed(&record, &[]), KEY);
        assert!(!agreeing.takeover("old"));
        assert!(agreeing.hosted_by("old"));
    }
}
