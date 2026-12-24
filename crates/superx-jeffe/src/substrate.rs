//! The seam: every call that leaves the process, one method for each.
//!
//! What each costs and when it is made is in specs/kernel/624_superx_jeffe.xml,
//! the element calls; the kernel makes no other. A test puts its own in front
//! of the real one to count a call, to fail it or never to answer it.

use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use surrealdb::engine::any::Any;
use surrealdb::types::{Object, RecordId, SurrealValue, Uuid, Value, Variables};
use surrealdb::Surreal;

use crate::connect::{open, Place};
use crate::error::{Answer, Failure};
use crate::rows::{Rows, Table};

const TYPES: &str =
    "SELECT id, uid, category FROM type::record('type_definition', $from>..) LIMIT $limit";
const TYPES_NAMED: &str =
    "SELECT id, uid, category FROM type_definition WHERE uid IN $uids LIMIT $limit";
const CURSOR_TYPE: &str = "SELECT id FROM cursor_type WHERE uid = $uid LIMIT 1";
const NAMES: &str =
    "SELECT id, target, type, payload.name AS name, payload.kind AS kind, valid_from \
                     FROM type::record('state_ledger', $from>..) LIMIT $limit";
const VALUE: &str = "SELECT payload, valid_from FROM state_ledger \
                     WHERE target = $target AND type = $t0 ORDER BY valid_from DESC LIMIT 1;";
const POSITION: &str = "SELECT id, subject, last_processed, metadata, valid_from FROM cursor \
                        WHERE subject = $s0 AND cursor_type = $type ORDER BY valid_from DESC LIMIT 1;";
const MODULE_RECORD: &str =
    "SELECT * FROM module WHERE uid = $uid ORDER BY valid_from DESC LIMIT 1";
const WRITE: &str = "BEGIN;
INSERT INTO type_definition $type_definition RETURN NONE;
INSERT INTO cursor_type $cursor_type RETURN NONE;
INSERT INTO entity $entity RETURN NONE;
INSERT INTO cursor $cursor RETURN NONE;
INSERT INTO state_ledger $state_ledger RETURN NONE;
INSERT INTO message $message RETURN NONE;
INSERT INTO telemetry_stream $telemetry_stream RETURN NONE;
COMMIT;";
const LEDGER: &str = "INSERT INTO module $rows RETURN NONE";

/// A type as it is read.
#[derive(Debug, Clone, SurrealValue)]
pub struct TypeRow {
    /// Its id.
    pub id: RecordId,
    /// Its name.
    pub uid: String,
    /// Node, edge or attribute.
    pub category: String,
}

/// The name in one row of the state ledger, when it holds one.
#[derive(Debug, Clone, SurrealValue)]
pub struct NameRow {
    /// The row's id.
    pub id: RecordId,
    /// The entity it is said of.
    pub target: RecordId,
    /// The attribute it is.
    #[surreal(rename = "type")]
    pub attribute: RecordId,
    /// The name, a text when there is one.
    pub name: Value,
    /// What kind of module, a text when it is a module's descriptor.
    pub kind: Value,
    /// When it was written.
    pub valid_from: DateTime<Utc>,
}

/// What an entity's attribute holds, and since when.
#[derive(Debug, Clone, SurrealValue)]
pub struct StateRow {
    /// What it holds.
    pub payload: Object,
    /// When it was written.
    pub valid_from: DateTime<Utc>,
}

/// A position as it was saved.
#[derive(Debug, Clone, SurrealValue)]
pub struct Position {
    /// The row's id.
    pub id: RecordId,
    /// The session it is of.
    pub subject: RecordId,
    /// How far its transcript was read, in the adapter's own terms.
    pub last_processed: Option<String>,
    /// What else the adapter keeps with it.
    pub metadata: Option<Object>,
    /// When it was written.
    pub valid_from: DateTime<Utc>,
}

/// A row of the module ledger.
#[derive(Debug, Clone, SurrealValue)]
pub struct ModuleRecord {
    /// The row's id.
    pub id: RecordId,
    /// The module's name.
    pub uid: String,
    /// The module's entity.
    pub entity: RecordId,
    /// `kernel_module` or `adapter`.
    pub kind: String,
    /// The version that registered.
    pub version: String,
    /// Whether the module's own database was made.
    pub provisioned: bool,
    /// When it was written.
    pub valid_from: DateTime<Utc>,
}

/// Every call that leaves the process.
#[async_trait]
pub trait Substrate: Send + Sync {
    /// Another socket to the same place, signed in.
    async fn connect(&self) -> Answer<Arc<dyn Substrate>>;
    /// Up to `limit` types with an id above `from`, in the order of their ids.
    async fn types(&self, from: Uuid, limit: u32) -> Answer<Vec<TypeRow>>;
    /// The types that have one of these names.
    async fn types_named(&self, uids: Vec<String>) -> Answer<Vec<TypeRow>>;
    /// The cursor type of this name.
    async fn cursor_type(&self, uid: String) -> Answer<Option<RecordId>>;
    /// Up to `limit` rows of the state ledger with an id above `from`, in the
    /// order of their ids. The one read no index serves.
    async fn names(&self, from: Uuid, limit: u32) -> Answer<Vec<NameRow>>;
    /// The newest row of each attribute of `target`, in their order.
    async fn values(
        &self,
        target: RecordId,
        attributes: Vec<RecordId>,
    ) -> Answer<Vec<Option<StateRow>>>;
    /// The newest position of each session, in their order.
    async fn positions(
        &self,
        cursor_type: RecordId,
        sessions: Vec<RecordId>,
    ) -> Answer<Vec<Option<Position>>>;
    /// The newest row of the module ledger for this name.
    async fn module_record(&self, uid: String) -> Answer<Option<ModuleRecord>>;
    /// Writes the rows, whole or not at all.
    async fn write(&self, rows: Rows) -> Answer<()>;
    /// Writes one row of the module ledger.
    async fn ledger(&self, row: ModuleRecord) -> Answer<()>;
}

/// The seam over a real connection.
pub struct Database {
    db: Surreal<Any>,
    /// Where it is; `None` for a connection given ready made.
    place: Option<Place>,
}

impl Database {
    pub(crate) fn at(place: Place, db: Surreal<Any>) -> Self {
        Self {
            db,
            place: Some(place),
        }
    }

    /// Over a connection that is signed in and has its database chosen, as a
    /// test makes it.
    #[must_use]
    pub fn from_db(db: Surreal<Any>) -> Self {
        Self { db, place: None }
    }

    async fn rows<T: SurrealValue>(&self, text: &str, vars: Variables) -> Answer<Vec<T>> {
        let mut answer = self
            .db
            .query(text)
            .bind(vars)
            .await
            .map_err(Failure::of_request)?;
        answer.take(0).map_err(refused)
    }

    async fn first<T: SurrealValue>(&self, text: &str, vars: Variables) -> Answer<Option<T>> {
        Ok(self.rows(text, vars).await?.into_iter().next())
    }

    /// The first row of each statement of a request.
    async fn first_of_each<T: SurrealValue>(
        &self,
        text: String,
        vars: Variables,
        count: usize,
    ) -> Answer<Vec<Option<T>>> {
        let mut answer = self
            .db
            .query(text)
            .bind(vars)
            .await
            .map_err(Failure::of_request)?;
        (0..count)
            .map(|at| {
                let rows: Vec<T> = answer.take(at).map_err(refused)?;
                Ok(rows.into_iter().next())
            })
            .collect()
    }
}

/// A read the engine answered with an error.
fn refused(error: surrealdb::Error) -> Failure {
    Failure::Refused(Box::new(error))
}

/// `one`, a whole statement whose item is `${letter}0`, once for each of
/// `count` items. Nothing but the count goes into the text; in one request the
/// statements each use their index, which a list of items in one would not.
fn repeated(one: &str, letter: char, count: usize) -> String {
    let item = format!("${letter}0");
    (0..count)
        .map(|at| one.replace(&item, &format!("${letter}{at}")))
        .collect()
}

/// The items of a repeated statement under the names it gives them.
fn numbered(letter: char, items: Vec<RecordId>) -> Variables {
    let mut vars = Variables::new();
    for (at, item) in items.into_iter().enumerate() {
        vars.insert(format!("{letter}{at}"), item);
    }
    vars
}

fn one_var(name: &str, value: impl SurrealValue) -> Variables {
    let mut vars = Variables::new();
    vars.insert(name, value);
    vars
}

fn page(from: Uuid, limit: u32) -> Variables {
    let mut vars = one_var("from", from);
    vars.insert("limit", limit);
    vars
}

#[derive(SurrealValue)]
struct IdRow {
    id: RecordId,
}

#[async_trait]
impl Substrate for Database {
    async fn connect(&self) -> Answer<Arc<dyn Substrate>> {
        let another = match &self.place {
            Some(place) => Self::at(place.clone(), open(place).await?),
            // A connection given ready made has no address: another session
            // on it is what there is.
            None => Self::from_db(self.db.clone()),
        };
        Ok(Arc::new(another))
    }

    async fn types(&self, from: Uuid, limit: u32) -> Answer<Vec<TypeRow>> {
        self.rows(TYPES, page(from, limit)).await
    }

    async fn types_named(&self, uids: Vec<String>) -> Answer<Vec<TypeRow>> {
        let limit = uids.len();
        let mut vars = one_var("uids", uids);
        vars.insert("limit", limit);
        self.rows(TYPES_NAMED, vars).await
    }

    async fn cursor_type(&self, uid: String) -> Answer<Option<RecordId>> {
        let row: Option<IdRow> = self.first(CURSOR_TYPE, one_var("uid", uid)).await?;
        Ok(row.map(|row| row.id))
    }

    async fn names(&self, from: Uuid, limit: u32) -> Answer<Vec<NameRow>> {
        self.rows(NAMES, page(from, limit)).await
    }

    async fn values(
        &self,
        target: RecordId,
        attributes: Vec<RecordId>,
    ) -> Answer<Vec<Option<StateRow>>> {
        let count = attributes.len();
        let mut vars = numbered('t', attributes);
        vars.insert("target", target);
        self.first_of_each(repeated(VALUE, 't', count), vars, count)
            .await
    }

    async fn positions(
        &self,
        cursor_type: RecordId,
        sessions: Vec<RecordId>,
    ) -> Answer<Vec<Option<Position>>> {
        let count = sessions.len();
        let mut vars = numbered('s', sessions);
        vars.insert("type", cursor_type);
        self.first_of_each(repeated(POSITION, 's', count), vars, count)
            .await
    }

    async fn module_record(&self, uid: String) -> Answer<Option<ModuleRecord>> {
        self.first(MODULE_RECORD, one_var("uid", uid)).await
    }

    async fn write(&self, mut rows: Rows) -> Answer<()> {
        let mut vars = Variables::new();
        for table in Table::ALL {
            vars.insert(table.name(), rows.take(table));
        }
        let mut answer = self
            .db
            .query(WRITE)
            .bind(vars)
            .await
            .map_err(Failure::of_request)?;
        let mut errors: Vec<_> = answer.take_errors().into_iter().collect();
        errors.sort_by_key(|(at, _)| *at);
        let errors = errors.into_iter().map(|(_, error)| error).collect();
        Failure::of_transaction(errors).map_or(Ok(()), Err)
    }

    async fn ledger(&self, row: ModuleRecord) -> Answer<()> {
        let vars = one_var("rows", vec![row]);
        let answer = self
            .db
            .query(LEDGER)
            .bind(vars)
            .await
            .map_err(Failure::of_request)?;
        answer.check().map(drop).map_err(refused)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repeated_statement_differs_in_its_item_alone() {
        let text = repeated(VALUE, 't', 12);
        assert_eq!(text.matches("LIMIT 1;").count(), 12);
        assert_eq!(
            text.matches("target = $target").count(),
            12,
            "the other names are left as they are"
        );
        for at in 0..12 {
            assert_eq!(text.matches(&format!("type = $t{at} ")).count(), 1);
        }
        assert_eq!(
            repeated(POSITION, 's', 2)
                .matches("cursor_type = $type")
                .count(),
            2
        );
    }

    #[test]
    fn every_table_of_the_write_has_its_insert_in_the_order_of_the_tables() {
        let inserts: Vec<&str> = WRITE
            .lines()
            .filter_map(|line| line.strip_prefix("INSERT INTO "))
            .collect();
        let expected: Vec<String> = Table::ALL
            .iter()
            .map(|table| format!("{0} ${0} RETURN NONE;", table.name()))
            .collect();
        assert_eq!(inserts, expected);
    }
}
