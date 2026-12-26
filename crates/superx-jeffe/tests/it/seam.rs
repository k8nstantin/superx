//! Proves 2, 3 and 15: every call under its limit, what an idle pass costs,
//! and forks.

use std::sync::Arc;

use superx_jeffe::value::{ToSql, Value};
use superx_jeffe::{
    Call, Database, Directory, Failure, Given, Kernel, KernelError, Landed, Limits, MachineClock,
    Outcome, Password, Place, Result,
};
use surrealdb::engine::any::Any;
use surrealdb::Surreal;
use tokio::net::TcpListener;

use crate::common::{
    at, count, database, limits, seqs, session_name, transcript, Transcript, AGENT, CURSOR, MODULE,
};
use crate::gate::{Act, Gate};

/// A kernel behind a gate, its types made.
async fn gated(db: &Surreal<Any>, limits: Limits) -> (Kernel, Gate) {
    let gate = Gate::before(Database::from_db(db.clone()));
    let kernel = Kernel::over(Arc::new(gate.clone()), limits, Box::new(MachineClock))
        .await
        .unwrap();
    kernel.seed_types(&[]).await.unwrap();
    gate.counted();
    (kernel, gate)
}

const EVERY_CALL: [Call; 10] = [
    Call::Connect,
    Call::Types,
    Call::TypesNamed,
    Call::CursorType,
    Call::Names,
    Call::Values,
    Call::Positions,
    Call::ModuleRecord,
    Call::Write,
    Call::Ledger,
];

/// A verb whose first call of the gate's is `call`.
async fn verb_with(call: Call, kernel: &Kernel, gate: &Gate, on: &Transcript) -> Result<()> {
    match call {
        Call::Connect => kernel.fork().await.map(drop),
        Call::Types => Kernel::over(
            Arc::new(gate.clone()),
            Limits::default(),
            Box::new(MachineClock),
        )
        .await
        .map(drop),
        Call::TypesNamed => kernel
            .values(&on.session, &["attr_nobody_made"])
            .await
            .map(drop),
        Call::CursorType => kernel.cursor_type(&CURSOR).await.map(drop),
        Call::Names => Directory::load(kernel, MODULE, AGENT).await.map(drop),
        Call::Values => kernel
            .values(&on.session, &["attr_module_status"])
            .await
            .map(drop),
        Call::Positions => kernel
            .positions(&on.cursor_type, std::slice::from_ref(&on.session))
            .await
            .map(drop),
        Call::Write => kernel.write(&on.batch(kernel, 1)).await.map(drop),
        // The ledger's calls never fail a verb: they are proved apart.
        Call::ModuleRecord | Call::Ledger => Ok(()),
        // The reader's have a seam of their own: lines.rs.
        Call::Heads | Call::Texts | Call::SessionNames => Ok(()),
    }
}

#[tokio::test]
async fn every_call_never_answered_ends_at_its_limit_and_the_next_goes_on() {
    let db = database().await;
    let (kernel, gate) = gated(&db, Limits::default()).await;
    let on = transcript(&kernel).await;
    for call in EVERY_CALL
        .into_iter()
        .filter(|call| !matches!(call, Call::ModuleRecord | Call::Ledger))
    {
        gate.next(call, [Act::Hold]);
        let error = verb_with(call, &kernel, &gate, &on).await.unwrap_err();
        tokio::time::resume();
        assert_eq!(error.outcome(), Some(Outcome::NotKnown), "{error}");
        assert!(
            matches!(&error, KernelError::Call { call: failed, failure: Failure::TimedOut { .. }, .. } if *failed == call)
        );
        verb_with(call, &kernel, &gate, &on).await.unwrap();
    }
}

#[tokio::test]
async fn every_call_that_fails_says_so_and_never_answers_with_nothing() {
    let db = database().await;
    let (kernel, gate) = gated(&db, Limits::default()).await;
    let on = transcript(&kernel).await;
    for call in EVERY_CALL
        .into_iter()
        .filter(|call| !matches!(call, Call::ModuleRecord | Call::Ledger))
    {
        gate.next(call, [Act::Fail]);
        let error = verb_with(call, &kernel, &gate, &on).await.unwrap_err();
        assert_eq!(error.outcome(), Some(Outcome::NotDone));
        assert!(error.to_string().contains("the gate refuses it"), "{error}");
        verb_with(call, &kernel, &gate, &on).await.unwrap();
    }
}

#[tokio::test]
async fn a_ledger_that_fails_or_never_answers_does_not_stop_a_registration() {
    let db = database().await;
    let (kernel, gate) = gated(&db, Limits::default()).await;
    let mut directory = Directory::load(&kernel, MODULE, AGENT).await.unwrap();
    let mut ids = Vec::new();
    for call in [Call::ModuleRecord, Call::Ledger] {
        gate.next(call, [Act::Fail]);
        ids.push(directory.register(&kernel).await.unwrap());
        gate.next(call, [Act::Hold]);
        ids.push(directory.register(&kernel).await.unwrap());
        tokio::time::resume();
    }
    ids.dedup();
    assert_eq!(ids.len(), 1);
    assert_eq!(
        count(&db, "module").await,
        0,
        "a ledger that could not be read gets no row"
    );
    assert_eq!(directory.register(&kernel).await.unwrap(), ids[0]);
    assert_eq!(count(&db, "module").await, 1);
}

#[tokio::test]
async fn an_idle_pass_is_one_call_however_many_the_sessions() {
    let db = database().await;
    let (kernel, gate) = gated(&db, Limits::default()).await;
    let mut directory = Directory::load(&kernel, MODULE, AGENT).await.unwrap();
    let module = directory.register(&kernel).await.unwrap();
    kernel
        .set_value(&module, "attr_x_secs", Value::Number(5.into()))
        .await
        .unwrap();
    let mut asked = 0;
    for more in [1, 40] {
        let sessions: Vec<_> = (asked..asked + more)
            .map(|n| session_name(&format!("s{n}")))
            .collect();
        asked += more;
        directory.sessions(&kernel, &sessions).await.unwrap();
        gate.counted();
        let ids = directory.sessions(&kernel, &sessions).await.unwrap();
        assert_eq!(ids.len(), sessions.len());
        kernel
            .values(&module, &["attr_module_status", "attr_x_secs"])
            .await
            .unwrap();
        assert_eq!(gate.counted(), [("values".to_string(), 1)]);
        kernel
            .values(&module, &["attr_module_status", "attr_nobody_made"])
            .await
            .unwrap();
        assert_eq!(
            gate.counted(),
            [("types_named".to_string(), 1), ("values".to_string(), 1)]
        );
    }
}

#[tokio::test]
async fn one_of_two_forks_is_dropped_and_the_other_goes_on_with_the_directory() {
    let db = database().await;
    let (kernel, _) = gated(&db, Limits::default()).await;
    let on = transcript(&kernel).await;
    let mut directory = Directory::load(&kernel, MODULE, AGENT).await.unwrap();
    let (one, other) = (kernel.fork().await.unwrap(), kernel.fork().await.unwrap());
    assert_eq!(
        one.write(&on.batch(&one, 3)).await.unwrap().landed,
        Landed::Now
    );
    drop((one, kernel));
    let mut batch = other.batch(&on.session, &on.cursor_type, at(3));
    batch.push(on.line(4));
    batch.reached(at(4));
    other.write(&batch).await.unwrap();
    assert_eq!(seqs(&db).await, [1, 2, 3, 4], "ids rise across forks");
    let position = other
        .positions(&on.cursor_type, std::slice::from_ref(&on.session))
        .await
        .unwrap()
        .remove(0);
    assert_eq!(
        position.unwrap().last_processed.as_deref(),
        Some("4"),
        "and so do times"
    );
    assert_eq!(
        directory
            .sessions(&other, &[session_name("s1")])
            .await
            .unwrap(),
        [on.session]
    );
}

fn silent_place(port: u16) -> Place {
    Place {
        endpoint: format!("ws://127.0.0.1:{port}"),
        namespace: "n".into(),
        database: "d".into(),
        password: Password::new("p".into()),
    }
}

#[tokio::test]
async fn connecting_to_a_port_that_stays_silent_ends_at_its_limit() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let accepting = tokio::spawn(async move {
        let mut open = Vec::new();
        while let Ok((socket, _)) = listener.accept().await {
            open.push(socket);
        }
    });
    let one_second = limits(Given {
        connect_secs: Some(1),
        ..Given::default()
    });
    let error = Kernel::connect(silent_place(port), one_second)
        .await
        .unwrap_err();
    accepting.abort();
    assert!(
        matches!(error.failure(), Some(Failure::TimedOut { .. })),
        "{error}"
    );
}

#[tokio::test]
async fn connecting_to_a_closed_port_fails_as_no_connection() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let error = Kernel::connect(silent_place(port), Limits::default())
        .await
        .unwrap_err();
    assert!(
        matches!(error.failure(), Some(Failure::NoConnection(_))),
        "{error}"
    );
    assert_eq!(error.outcome(), Some(Outcome::NotDone));
}

#[tokio::test]
async fn an_error_names_the_call_and_what_it_was_on() {
    let db = database().await;
    let (kernel, gate) = gated(&db, Limits::default()).await;
    let on = transcript(&kernel).await;
    gate.next(Call::Values, [Act::Fail]);
    let error = kernel
        .values(&on.session, &["attr_module_status"])
        .await
        .unwrap_err();
    let expected = format!(
        "values of {}: not done: refused: the gate refuses it",
        on.session.to_sql()
    );
    assert_eq!(error.to_string(), expected);
}
