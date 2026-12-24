//! Values: what an entity holds now, and setting one.
//!
//! A value is the attribute's newest row, `{value: V}`. The on/off switch of a
//! module, `attr_module_status`, is one of them.

use std::collections::HashMap;

use surrealdb::types::{RecordId, ToSql, Value};

use crate::error::{Call, KernelError, Result};
use crate::kernel::Kernel;
use crate::rows::object;
use crate::substrate::StateRow;
use crate::types::{Category, MemoryTier};

/// The value a row holds.
fn value_in(row: StateRow, name: &str, entity: &RecordId) -> Result<Value> {
    row.payload
        .into_inner()
        .remove("value")
        .ok_or_else(|| KernelError::WrongShape {
            on: format!("{name} of {}", entity.to_sql()),
            expected: "{value: V}",
        })
}

impl Kernel {
    /// What each of `names` holds now on `entity`; one never set is absent.
    ///
    /// One call for all of them, each by its index. A second, for as long as
    /// one of them has a type nobody ever made.
    ///
    /// # Errors
    ///
    /// [`KernelError::Call`] when the read fails;
    /// [`KernelError::WrongShape`] when a row holds no `value`, naming it.
    pub async fn values(
        &self,
        entity: &RecordId,
        names: &[&str],
    ) -> Result<HashMap<String, Value>> {
        self.look_up(names).await?;
        let known: Vec<(&str, RecordId)> = names
            .iter()
            .filter_map(|name| self.types().get(name).map(|id| (*name, id)))
            .collect();
        let mut values = HashMap::with_capacity(known.len());
        for part in known.chunks(self.limits.read_items) {
            let attributes = part.iter().map(|(_, id)| id.clone()).collect();
            let call = self.substrate.values(entity.clone(), attributes);
            let rows = self.ask(Call::Values, &entity.to_sql(), call).await?;
            // One never set on this entity has no row, and is absent.
            let set = part
                .iter()
                .zip(rows)
                .filter_map(|((name, _), row)| Some((*name, row?)));
            for (name, row) in set {
                values.insert(name.to_string(), value_in(row, name, entity)?);
            }
        }
        Ok(values)
    }

    /// Sets a value: a row more, the old ones stay. Makes the type when it is
    /// new. One call, or two the first time.
    ///
    /// Sent again after no answer, the history may hold the value twice; what
    /// is current is right.
    ///
    /// # Errors
    ///
    /// [`KernelError::Call`] when the write fails.
    pub async fn set_value(&self, entity: &RecordId, name: &str, value: Value) -> Result<()> {
        self.look_up(&[name]).await?;
        let mut draft = self.draft();
        let held = self.types().get(name);
        let is_new = held.is_none();
        let attribute = held.unwrap_or_else(|| {
            draft.type_definition(name, Category::Attribute, MemoryTier::Working)
        });
        draft.state(entity, &attribute, object([("value", value)]));
        self.send(draft.into_rows(), &format!("{name} of {}", entity.to_sql()))
            .await?;
        if is_new {
            self.types().hold(name.to_string(), attribute);
        }
        Ok(())
    }
}
