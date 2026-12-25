//! A database of the tests' own, in memory and with no engine behind it: for
//! the tests that let time pass on tokio's paused clock, which an engine's own
//! timers do not stand, and for those with many transcripts. It keeps every
//! row as it is written, refuses a key that is there, and answers what the
//! kernel asks from those rows.

use std::sync::{Arc, Mutex, MutexGuard};

use async_trait::async_trait;
use superx_jeffe::value::{Object, RecordId, RecordIdKey, SurrealValue, ToSql, Uuid, Value};
use superx_jeffe::{
    Answer, Failure, ModuleRecord, NameRow, Position, Row, Rows, StateRow, Substrate, Table,
    TypeRow,
};

#[derive(Default)]
struct Kept {
    rows: Vec<(Table, Row)>,
    ledger: Vec<ModuleRecord>,
}

#[derive(Clone, Default)]
pub struct Mem(Arc<Mutex<Kept>>);

/// A row with its id among its fields, as it is read.
fn whole(row: &Row) -> Object {
    let mut object = row.fields.clone();
    object.insert("id", row.id.clone());
    object
}

fn read<T: SurrealValue>(object: Object) -> T {
    T::from_value(Value::Object(object)).expect("a row of the shape asked for")
}

fn key(id: &RecordId) -> Uuid {
    let RecordIdKey::Uuid(key) = &id.key else {
        panic!("{} is no UUID", id.to_sql());
    };
    *key
}

fn holds(row: &Row, field: &str, id: &RecordId) -> bool {
    row.fields.get(field) == Some(&Value::RecordId(id.clone()))
}

impl Mem {
    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.0.lock().expect("what is kept")
    }

    /// Every row of `table`, in the order written.
    pub fn rows(&self, table: Table) -> Vec<Object> {
        let kept = self.kept();
        let of_it = kept.rows.iter().filter(|(t, _)| *t == table);
        of_it.map(|(_, row)| whole(row)).collect()
    }

    /// The newest row of `table` for which `is_it`, by its time.
    fn newest(&self, table: Table, is_it: impl Fn(&Row) -> bool) -> Option<Object> {
        let kept = self.kept();
        let of_it = kept
            .rows
            .iter()
            .filter(|(t, row)| *t == table && is_it(row));
        let at = |row: &Row| match row.fields.get("valid_from") {
            Some(Value::Datetime(at)) => *at,
            other => panic!("a time: {other:?}"),
        };
        of_it
            .max_by_key(|(_, row)| at(row))
            .map(|(_, row)| whole(row))
    }

    /// Up to `limit` rows of `table` with an id above `from`, by their ids.
    fn page(&self, table: Table, from: Uuid, limit: u32) -> Vec<Object> {
        let mut rows: Vec<(Uuid, Object)> = {
            let kept = self.kept();
            let of_it = kept.rows.iter().filter(|(t, _)| *t == table);
            of_it.map(|(_, row)| (key(&row.id), whole(row))).collect()
        };
        rows.retain(|(id, _)| *id > from);
        rows.sort_by_key(|(id, _)| *id);
        rows.truncate(usize::try_from(limit).expect("small"));
        rows.into_iter().map(|(_, row)| row).collect()
    }
}

#[async_trait]
impl Substrate for Mem {
    async fn connect(&self) -> Answer<Arc<dyn Substrate>> {
        Ok(Arc::new(self.clone()))
    }
    async fn types(&self, from: Uuid, limit: u32) -> Answer<Vec<TypeRow>> {
        let page = self.page(Table::TypeDefinition, from, limit);
        Ok(page.into_iter().map(read).collect())
    }
    async fn types_named(&self, uids: Vec<String>) -> Answer<Vec<TypeRow>> {
        let types = self.rows(Table::TypeDefinition).into_iter().map(read);
        Ok(types.filter(|t: &TypeRow| uids.contains(&t.uid)).collect())
    }
    async fn cursor_type(&self, uid: String) -> Answer<Option<RecordId>> {
        let of_uid = |row: &Row| row.fields.get("uid") == Some(&Value::String(uid.clone()));
        let kept = self.kept();
        let mut types = kept.rows.iter().filter(|(t, _)| *t == Table::CursorType);
        Ok(types
            .find(|(_, row)| of_uid(row))
            .map(|(_, row)| row.id.clone()))
    }
    async fn names(&self, from: Uuid, limit: u32) -> Answer<Vec<NameRow>> {
        let page = self.page(Table::StateLedger, from, limit);
        let named = page.into_iter().map(|mut row| {
            let said = |field: &str| match row.get("payload") {
                Some(Value::Object(payload)) => payload.get(field).cloned().unwrap_or_default(),
                other => panic!("a payload: {other:?}"),
            };
            let (name, kind) = (said("name"), said("kind"));
            row.insert("name", name);
            row.insert("kind", kind);
            read(row)
        });
        Ok(named.collect())
    }
    async fn values(
        &self,
        target: RecordId,
        attributes: Vec<RecordId>,
    ) -> Answer<Vec<Option<StateRow>>> {
        let newest = |attribute: &RecordId| {
            self.newest(Table::StateLedger, |row| {
                holds(row, "target", &target) && holds(row, "type", attribute)
            })
        };
        Ok(attributes.iter().map(|a| newest(a).map(read)).collect())
    }
    async fn positions(
        &self,
        cursor_type: RecordId,
        sessions: Vec<RecordId>,
    ) -> Answer<Vec<Option<Position>>> {
        let newest = |session: &RecordId| {
            self.newest(Table::Cursor, |row| {
                holds(row, "subject", session) && holds(row, "cursor_type", &cursor_type)
            })
        };
        Ok(sessions.iter().map(|s| newest(s).map(read)).collect())
    }
    async fn module_record(&self, uid: String) -> Answer<Option<ModuleRecord>> {
        let kept = self.kept();
        Ok(kept.ledger.iter().rev().find(|row| row.uid == uid).cloned())
    }
    async fn write(&self, rows: Rows) -> Answer<()> {
        let mut kept = self.kept();
        for (table, row) in rows.iter() {
            let is_there = |(t, there): &(Table, Row)| *t == table && there.id == row.id;
            if matches!(table, Table::Entity | Table::Cursor) && kept.rows.iter().any(is_there) {
                let id = row.id.to_sql();
                return Err(Failure::Exists { id });
            }
        }
        let new: Vec<_> = rows.iter().map(|(t, row)| (t, row.clone())).collect();
        kept.rows.extend(new);
        Ok(())
    }
    async fn ledger(&self, row: ModuleRecord) -> Answer<()> {
        self.kept().ledger.push(row);
        Ok(())
    }
}
