//! The reading on the tests' own database, its passes at times a test gives.

use std::sync::Arc;

use chrono::{DateTime, FixedOffset, TimeDelta, Utc};
use serde_json::{json, Value as Json};
use superx_dashboard::desk::Desk;
use superx_dashboard::held::Held;
use superx_dashboard::looks::adapters::Places;
use superx_dashboard::looks::Clock;
use superx_dashboard::read::Reading;
use superx_dashboard::serve::{looks, Started};
use superx_dashboard::start;
use superx_dashboard::time::Zone;
use superx_dashboard::Error;
use superx_jeffe::value::{RecordId, SurrealValue as _, Value};
use superx_jeffe::{Given, Kernel, Limits, MachineClock, Reader};

use crate::gate::Gate;
use crate::mem::Mem;
use crate::programs::Programs;
use crate::store::Store;

/// Noon of the day the tests are at.
pub fn at(secs: i64) -> DateTime<Utc> {
    let noon: DateTime<Utc> = "2026-12-26T12:00:00Z".parse().unwrap();
    noon + TimeDelta::seconds(secs)
}

pub fn zone() -> Zone {
    Zone::Fixed(FixedOffset::east_opt(0).unwrap())
}

/// The time a test is at: noon, and what went by on tokio's paused clock.
pub fn clock() -> Clock {
    let began = tokio::time::Instant::now();
    Arc::new(move || at(0) + TimeDelta::from_std(began.elapsed()).unwrap())
}

pub struct Rig {
    pub gate: Gate,
    pub store: Store,
    pub held: Arc<Held>,
    pub desk: Arc<Desk>,
    pub kernel: Kernel,
    pub entity: RecordId,
}

impl Rig {
    /// Registered, with one session, 1, named `claude_code/one`. A page has
    /// seven rows and a question for texts at most five.
    pub async fn new() -> Self {
        let given = Given {
            page_rows: Some(7),
            read_items: Some(5),
            ..Given::default()
        };
        Self::with(Limits::from_given(&given).0).await
    }

    pub async fn with(limits: Limits) -> Self {
        let mem = Mem::default();
        let gate = mem.gate.clone();
        let store = Store::before(gate.clone());
        let kernel = Kernel::over(Arc::new(mem.clone()), limits, Box::new(MachineClock))
            .await
            .unwrap();
        let entity = start::register(&kernel, &mut None).await.unwrap();
        store.name(1, at(-90_000), "claude_code/one");
        let held = Arc::new(Held::new().unwrap());
        let reader = Reader::over(&kernel, Arc::new(store.clone()))
            .await
            .unwrap();
        let desk = Arc::new(Desk::beside(&reader, Arc::clone(&held.turn)));
        Self {
            gate,
            store,
            held,
            desk,
            kernel,
            entity,
        }
    }

    /// A reading that begins now, as after a start.
    pub async fn begin(&mut self) -> Reading {
        self.held = Arc::new(Held::new().unwrap());
        let reader = Reader::over(&self.kernel, Arc::new(self.store.clone()))
            .await
            .unwrap();
        self.desk = Arc::new(Desk::beside(&reader, Arc::clone(&self.held.turn)));
        let (kernel, entity) = (self.kernel.clone(), self.entity.clone());
        let held = Arc::clone(&self.held);
        let reading = Reading::begin(kernel, reader, entity, held, (zone(), at(0)))
            .await
            .unwrap();
        self.gate.made();
        reading
    }

    /// Everything that runs, from now on, its commands answered by `programs`.
    pub async fn started(&mut self, programs: &Programs) -> Started {
        let reading = self.begin().await;
        let commands = Arc::new(programs.clone());
        let places = Places {
            instance: "/i".into(),
            home: Some("/h".into()),
        };
        let looks = looks(reading, &self.held, &(commands as _), zone(), places);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        Started {
            kernel: self.kernel.clone(),
            entity: self.entity.clone(),
            held: Arc::clone(&self.held),
            desk: Arc::clone(&self.desk),
            looks,
            port: listener.local_addr().unwrap().port(),
            listener,
            zone: zone(),
            clock: clock(),
        }
    }

    /// A parameter, set as the operator sets one.
    pub async fn set(&self, name: &str, value: Json) {
        let value = Value::from_value(value.into_value()).unwrap();
        let name = format!("attr_dashboard_{name}");
        self.kernel
            .set_value(&self.entity, &name, value)
            .await
            .unwrap();
        self.gate.made();
    }
}

/// A line of one block of the reply `id`, written `secs` after noon.
pub fn reply(id: &str, secs: i64, written: u64) -> String {
    let uuid = superx_jeffe::value::Uuid::new_v7().to_string();
    json!({ "type": "assistant", "uuid": uuid, "timestamp": at(secs), "message": {
        "id": id, "model": "claude-opus-5-6", "usage": { "output_tokens": written }, "content": [] } })
    .to_string()
}

/// A line of the reply `id` in the folder and on the branch of a task.
pub fn work(id: &str, secs: i64) -> String {
    let mut line: Json = serde_json::from_str(&reply(id, secs, 10)).unwrap();
    line["cwd"] = json!("/w/kite");
    line["gitBranch"] = json!("7-tail");
    line.to_string()
}

/// How often a failed pass was for want of an answer.
pub fn is_unanswered<T>(passed: Result<T, Error>) -> bool {
    passed.is_err_and(|e| e.is_unanswered())
}
