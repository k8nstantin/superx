//! Proves 4, 5, 6 and the registration of 14: one name, one entity.

use std::sync::Arc;

use superx_jeffe::value::{ToSql, Value};
use superx_jeffe::{
    Call, Database, Directory, Given, Kernel, Lifecycle, Limits, MachineClock, ModuleDescriptor,
    Outcome,
};
use surrealdb::engine::any::Any;
use surrealdb::Surreal;
use tokio::sync::Mutex;

use crate::common::{
    count, database, field, kernel_on, limits, object, rows, session_name, text, AGENT, MODULE,
};
use crate::gate::{Act, Gate};

/// How many rows hold each name, by its session's key, among the descriptors.
async fn descriptors_of(db: &Surreal<Any>, key: &str) -> usize {
    let session = text(key).to_sql();
    rows(db, "state_ledger")
        .await
        .iter()
        .filter(|row| matches!(row.get("payload"), Some(Value::Object(said)) if field(said, "session") == session))
        .count()
}

async fn events(db: &Surreal<Any>, name: &str) -> usize {
    let name = text(name).to_sql();
    rows(db, "telemetry_stream")
        .await
        .iter()
        .filter(|row| field(row, "lifecycle_event") == name)
        .count()
}

#[tokio::test]
async fn eight_tasks_that_ask_for_one_new_session_get_one_entity() {
    let db = database().await;
    let kernel = kernel_on(&db, Limits::default()).await;
    let directory = Arc::new(Mutex::new(
        Directory::load(&kernel, MODULE, AGENT).await.unwrap(),
    ));
    let mut tasks = Vec::new();
    for _ in 0..8 {
        let (kernel, directory) = (kernel.clone(), Arc::clone(&directory));
        tasks.push(tokio::spawn(async move {
            let ids = directory
                .lock()
                .await
                .sessions(&kernel, &[session_name("new"), session_name("new")])
                .await;
            ids.unwrap()
        }));
    }
    let mut ids = Vec::new();
    for task in tasks {
        ids.extend(task.await.unwrap());
    }
    assert_eq!(ids.len(), 16);
    ids.dedup();
    assert_eq!(ids.len(), 1);
    assert_eq!(count(&db, "entity").await, 2, "the agent and the session");
    assert_eq!(descriptors_of(&db, "new").await, 1);
    assert_eq!(events(&db, "session_discovered").await, 1);
    assert_eq!(events(&db, "agent_discovered").await, 1);
}

#[tokio::test]
async fn an_entity_is_never_there_without_its_descriptor() {
    let db = database().await;
    // The descriptor's type is made wrong before the kernel makes its own, so
    // the engine refuses each session's descriptor, after its entity.
    db.query(
        "CREATE type::record('type_definition', rand::uuid::v7()) CONTENT { uid: $uid, category: 'node', \
         is_acyclic: true, memory_tier: 'core', valid_from: time::now() }",
    )
    .bind(("uid", "attr_session_descriptor"))
    .await
    .unwrap()
    .check()
    .unwrap();
    let kernel = kernel_on(&db, Limits::default()).await;
    let mut directory = Directory::load(&kernel, MODULE, AGENT).await.unwrap();
    directory.agent(&kernel).await.unwrap();
    let error = directory
        .sessions(&kernel, &[session_name("a"), session_name("b")])
        .await
        .unwrap_err();
    assert_eq!(error.outcome(), Some(Outcome::NotDone), "{error}");
    assert!(
        error.to_string().contains("attribute"),
        "the schema's reason: {error}"
    );
    assert_eq!(count(&db, "entity").await, 1, "only the agent is there");
    assert_eq!(
        (
            descriptors_of(&db, "a").await,
            events(&db, "session_discovered").await
        ),
        (0, 0)
    );
    directory.register(&kernel).await.unwrap();
    assert_eq!(
        count(&db, "entity").await,
        2,
        "what can never be written does not stand in the way"
    );
}

#[tokio::test]
async fn a_new_name_whose_answer_is_lost_still_gets_one_entity() {
    let db = database().await;
    let gate = Gate::before(Database::from_db(db.clone()));
    let kernel = Kernel::over(
        Arc::new(gate.clone()),
        Limits::default(),
        Box::new(MachineClock),
    )
    .await
    .unwrap();
    kernel.seed_types(&[]).await.unwrap();
    let mut directory = Directory::load(&kernel, MODULE, AGENT).await.unwrap();
    // The answers of the module, of the agent and of two sessions are lost, or
    // the write is, or another write comes first when it is sent again.
    for (at, lost) in [[Act::LoseAnswer, Act::Conflict], [Act::Hold, Act::Conflict]]
        .into_iter()
        .enumerate()
    {
        let sessions = [
            session_name(&format!("a{at}")),
            session_name(&format!("b{at}")),
        ];
        gate.next(Call::Write, lost);
        let error = directory.sessions(&kernel, &sessions).await.unwrap_err();
        assert_eq!(error.outcome(), Some(Outcome::NotKnown), "{error}");
        tokio::time::resume();
        directory.sessions(&kernel, &sessions).await.unwrap_err();
        // Now another name is asked for.
        directory
            .sessions(
                &kernel,
                &[session_name(&format!("c{at}")), sessions[0].clone()],
            )
            .await
            .unwrap();
        directory.sessions(&kernel, &sessions).await.unwrap();
        for key in ["a", "b", "c"] {
            assert_eq!(
                descriptors_of(&db, &format!("{key}{at}")).await,
                1,
                "{key}{at}"
            );
        }
    }
    gate.next(Call::Write, [Act::LoseAnswer]);
    directory.register(&kernel).await.unwrap_err();
    tokio::time::resume();
    let module = directory.register(&kernel).await.unwrap();
    let again = Directory::load(&kernel, MODULE, AGENT)
        .await
        .unwrap()
        .register(&kernel)
        .await
        .unwrap();
    assert_eq!(module, again);
    assert_eq!(
        count(&db, "entity").await,
        1 + 6 + 1,
        "the agent, the sessions, the module"
    );
}

#[tokio::test]
async fn a_name_belongs_to_the_entity_that_holds_it_now() {
    let db = database().await;
    let kernel = kernel_on(&db, Limits::default()).await;
    let mut directory = Directory::load(&kernel, MODULE, AGENT).await.unwrap();
    let ids = directory
        .sessions(&kernel, &[session_name("x"), session_name("b")])
        .await
        .unwrap();
    let rename = |entity: Value, name: &'static str| {
        let db = db.clone();
        async move {
            let payload = Value::Object(object(&[("name", text(name))]));
            db.query(
                "CREATE type::record('state_ledger', rand::uuid::v7()) CONTENT { target: $entity, payload: $payload, \
                 valid_from: time::now(), \
                 type: (SELECT VALUE id FROM ONLY type_definition WHERE uid = 'attr_session_descriptor' LIMIT 1) }",
            )
            .bind(("entity", entity))
            .bind(("payload", payload))
            .await
            .unwrap()
            .check()
            .unwrap();
        }
    };
    // B takes x, then is renamed y: x finds A.
    rename(Value::RecordId(ids[1].clone()), "agent-x/x").await;
    let mut taken = Directory::load(&kernel, MODULE, AGENT).await.unwrap();
    assert_eq!(
        taken.sessions(&kernel, &[session_name("x")]).await.unwrap(),
        [ids[1].clone()],
        "the one named last"
    );
    rename(Value::RecordId(ids[1].clone()), "agent-x/y").await;
    let mut now = Directory::load(&kernel, MODULE, AGENT).await.unwrap();
    assert_eq!(
        now.sessions(&kernel, &[session_name("x"), session_name("y")])
            .await
            .unwrap(),
        ids
    );
    let entities = count(&db, "entity").await;
    assert_ne!(
        now.sessions(&kernel, &[session_name("b")]).await.unwrap()[0],
        ids[1],
        "a name let go is free"
    );
    assert_eq!(count(&db, "entity").await, entities + 1);
}

#[tokio::test]
async fn types_and_names_over_many_pages_are_each_read_once() {
    let db = database().await;
    let wide = kernel_on(&db, Limits::default()).await;
    let mut directory = Directory::load(&wide, MODULE, AGENT).await.unwrap();
    let names: Vec<_> = (0..25).map(|n| session_name(&format!("s{n}"))).collect();
    let ids = directory.sessions(&wide, &names).await.unwrap();
    let ledger = count(&db, "state_ledger").await;
    assert_eq!(ledger, 26);
    // Pages that end inside the table, at its end, and one row past it.
    for page_rows in [1, 7, 13, 26, 27] {
        let gate = Gate::before(Database::from_db(db.clone()));
        let limits = limits(Given {
            page_rows: Some(page_rows),
            ..Given::default()
        });
        let kernel = Kernel::over(Arc::new(gate.clone()), limits, Box::new(MachineClock))
            .await
            .unwrap();
        let types = 11 / page_rows + 1;
        assert_eq!(
            gate.counted(),
            [("types".to_string(), usize::try_from(types).unwrap())]
        );
        let mut directory = Directory::load(&kernel, MODULE, AGENT).await.unwrap();
        let pages = 26 / page_rows + 1;
        assert_eq!(
            gate.counted(),
            [("names".to_string(), usize::try_from(pages).unwrap())],
            "every type is held"
        );
        assert_eq!(directory.sessions(&kernel, &names).await.unwrap(), ids);
        assert_eq!(gate.counted(), [], "every name is held");
    }
}

#[tokio::test]
async fn a_program_registers_once_by_name_and_its_version_follows() {
    let db = database().await;
    let kernel = kernel_on(&db, Limits::default()).await;
    let first = Directory::load(&kernel, MODULE, AGENT)
        .await
        .unwrap()
        .register(&kernel)
        .await
        .unwrap();
    db.query("CREATE type::record('module', rand::uuid::v7()) CONTENT { uid: $uid, entity: $entity, kind: 'adapter', \
              version: '1', provisioned: true, valid_from: time::now() }")
        .bind(("uid", MODULE.name))
        .bind(("entity", first.clone()))
        .await
        .unwrap()
        .check()
        .unwrap();
    let newer = ModuleDescriptor {
        version: "2.0.0",
        ..MODULE
    };
    let mut directory = Directory::load(&kernel, newer, AGENT).await.unwrap();
    assert_eq!(directory.register(&kernel).await.unwrap(), first);
    let ledger = rows(&db, "module").await;
    let last = ledger.last().unwrap();
    assert_eq!(
        (field(last, "version"), field(last, "provisioned")),
        (text("2.0.0").to_sql(), "true".to_string())
    );
    // Of the same name and another kind it is another program.
    let module = ModuleDescriptor {
        kind: superx_jeffe::ModuleKind::KernelModule,
        ..MODULE
    };
    let other = Directory::load(&kernel, module, AGENT)
        .await
        .unwrap()
        .register(&kernel)
        .await
        .unwrap();
    assert_ne!(other, first);
}

#[tokio::test]
async fn each_mark_is_the_state_that_holds_and_has_its_event() {
    let db = database().await;
    let kernel = kernel_on(&db, Limits::default()).await;
    let module = Directory::load(&kernel, MODULE, AGENT)
        .await
        .unwrap()
        .register(&kernel)
        .await
        .unwrap();
    let marks = [
        (Lifecycle::Starting, "starting"),
        (
            Lifecycle::Active {
                startup: std::time::Duration::from_millis(7),
            },
            "active",
        ),
        (
            Lifecycle::Failed {
                error: "e".into(),
                failed_during: "d".into(),
            },
            "failed",
        ),
        (Lifecycle::Disabled, "disabled"),
    ];
    for (mark, tag) in marks {
        kernel.mark(&module, MODULE.name, &mark).await.unwrap();
        let newest: Option<String> = db
            .query("SELECT VALUE payload.tag FROM state_ledger WHERE target = $module AND payload.tag != NONE ORDER BY id DESC LIMIT 1")
            .bind(("module", module.clone()))
            .await
            .unwrap()
            .take(0)
            .unwrap();
        assert_eq!(newest.as_deref(), Some(tag));
        assert_eq!(events(&db, &format!("module_{tag}")).await, 1);
    }
}
