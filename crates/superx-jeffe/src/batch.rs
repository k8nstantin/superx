//! Batches: the lines of one transcript and the position after them, written
//! together or not at all.

use surrealdb::types::{Object, RecordId, ToSql, Uuid};

use crate::error::{Call, Result};
use crate::kernel::{Kernel, Landed};
use crate::limits::Limits;
use crate::rows::{NewEvent, NewMessage};
use crate::substrate::Position;
use crate::weigh::Weight;

/// How far a transcript was read, in the adapter's own terms.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Reached {
    /// The place, an offset or a line.
    pub last_processed: Option<String>,
    /// What else the adapter keeps with it.
    pub metadata: Option<Object>,
}

/// What a line of a transcript becomes.
#[derive(Debug, Clone)]
pub enum Line {
    /// A line of the conversation.
    Message(NewMessage),
    /// An event.
    Event(NewEvent),
}

/// What became of a line offered to a batch.
#[derive(Debug)]
pub enum Pushed {
    /// It is in the batch.
    Taken,
    /// The batch is full; the line is given back, for the next one.
    Full(Box<Line>),
}

/// The lines of one transcript and the position after them.
///
/// It keeps the id of its position from the start. So it can be sent again
/// after no answer, as often as it takes, and lands once: until
/// [`Kernel::write`] says so, the same batch is sent, never a new one made of
/// the same lines.
#[derive(Debug, Clone)]
pub struct Batch {
    session: RecordId,
    cursor_type: RecordId,
    key: Uuid,
    lines: Vec<Line>,
    reached: Reached,
    weight: Weight,
    limits: Limits,
}

impl Batch {
    /// Offers a line. The batch is full at the most rows, bytes or parts the
    /// limits allow; the first line is always taken, so one larger than a
    /// batch goes alone. No call.
    pub fn push(&mut self, line: Line) -> Pushed {
        let own = match &line {
            Line::Message(message) => Weight::of_message(message),
            Line::Event(event) => Weight::of_event(event),
        };
        let with = self.weight.and(own);
        let is_over = self.lines.len() >= self.limits.batch_rows
            || with.bytes() > self.limits.batch_bytes
            || with.parts > self.limits.batch_parts;
        if is_over && !self.lines.is_empty() {
            return Pushed::Full(Box::new(line));
        }
        self.weight = with;
        self.lines.push(line);
        Pushed::Taken
    }

    /// Sets the position after the lines taken so far.
    pub fn reached(&mut self, reached: Reached) {
        self.reached = reached;
    }

    /// Whether it holds no line.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }
}

/// How a batch was written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Written {
    /// By this call, or by an earlier try.
    pub landed: Landed,
    /// The lines written, the position not counted.
    pub rows: usize,
    /// About how many bytes they are.
    pub bytes: usize,
}

impl Kernel {
    /// An empty batch for the transcript of `session`, with the position it
    /// starts at. No call.
    #[must_use]
    pub fn batch(&self, session: &RecordId, cursor_type: &RecordId, from: Reached) -> Batch {
        Batch {
            session: session.clone(),
            cursor_type: cursor_type.clone(),
            key: self.new_key(),
            lines: Vec::new(),
            reached: from,
            weight: Weight::default(),
            limits: self.limits,
        }
    }

    /// Writes a batch: its lines and its position, whole or not at all. One
    /// call.
    ///
    /// # Errors
    ///
    /// [`crate::KernelError::Call`]. Unless its failure is final, the caller
    /// sends the same batch again when it sees fit.
    pub async fn write(&self, batch: &Batch) -> Result<Written> {
        let mut draft = self.draft();
        for line in &batch.lines {
            match line {
                Line::Message(message) => draft.message(message),
                Line::Event(event) => draft.event(event),
            };
        }
        let key = draft.cursor(
            batch.key,
            (&batch.session, &batch.cursor_type),
            batch.reached.last_processed.as_deref(),
            batch.reached.metadata.as_ref(),
        );
        let landed = self
            .send_keyed(draft.into_rows(), &[key], &batch.session.to_sql())
            .await?;
        Ok(Written {
            landed,
            rows: batch.lines.len(),
            bytes: batch.weight.bytes(),
        })
    }

    /// The newest position of each session, in the order asked; one never
    /// written is absent. One call for each `read_items` sessions.
    ///
    /// # Errors
    ///
    /// [`crate::KernelError::Call`] when a read fails.
    pub async fn positions(
        &self,
        cursor_type: &RecordId,
        sessions: &[RecordId],
    ) -> Result<Vec<Option<Position>>> {
        let mut positions = Vec::with_capacity(sessions.len());
        for part in sessions.chunks(self.limits.read_items) {
            let on = format!("{} sessions", part.len());
            let call = self.substrate.positions(cursor_type.clone(), part.to_vec());
            positions.extend(self.ask(Call::Positions, &on, call).await?);
        }
        Ok(positions)
    }
}
