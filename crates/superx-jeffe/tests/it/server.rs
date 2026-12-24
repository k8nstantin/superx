//! What only a real server shows: connecting, and that it does not answer what
//! the kernel refuses to send. They run when `SUPERX_JEFFE_TEST_SERVER` names
//! a scratch server (gate G4 of the spec), and prove nothing when it does not.

use std::time::Duration;

use superx_jeffe::value::{Array, Object, Value};
use superx_jeffe::{
    Call, Failure, Given, Kernel, KernelError, Landed, Limits, Line, Outcome, Password, Place,
    Reached,
};
use surrealdb::engine::any::connect;
use tokio::io::copy_bidirectional;
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

use crate::common::{
    count, kernel_on, limits, named_database, object, place, seqs, server, transcript,
};

const WRONG: &str = "a-password-that-is-wrong";

#[tokio::test]
async fn on_a_scratch_server_a_kernel_connects_forks_and_writes() {
    if server().is_none() {
        return;
    }
    let (db, name) = named_database().await;
    let kernel = Kernel::connect(place(&name), Limits::default())
        .await
        .unwrap();
    kernel.seed_types(&[]).await.unwrap();
    let on = transcript(&kernel).await;
    let fork = kernel.fork().await.unwrap();
    drop(kernel);
    assert_eq!(
        fork.write(&on.batch(&fork, 500)).await.unwrap().landed,
        Landed::Now
    );
    assert_eq!(seqs(&db).await, (1..=500).collect::<Vec<i64>>());

    let wrong = Place {
        password: Password::new(WRONG.into()),
        ..place(&name)
    };
    let error = Kernel::connect(wrong, Limits::default()).await.unwrap_err();
    assert!(
        matches!(
            &error,
            KernelError::Call {
                call: Call::Connect,
                failure: Failure::Refused(_),
                ..
            }
        ),
        "{error}"
    );
    assert_eq!(error.outcome(), Some(Outcome::NotDone));
    assert!(!format!("{error} {error:?}").contains(WRONG));
}

/// A way to the server that can be cut.
struct Wire {
    port: u16,
    carrying: JoinHandle<()>,
}

impl Wire {
    async fn to_server() -> Self {
        let server = server().unwrap().replace("ws://", "");
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let carrying = tokio::spawn(async move {
            let (mut near, _) = listener.accept().await.unwrap();
            drop(listener);
            let mut far = TcpStream::connect(server).await.unwrap();
            // It ends with an error when it is cut, which is what it is for.
            drop(copy_bidirectional(&mut near, &mut far).await);
        });
        Self { port, carrying }
    }

    async fn cut(self) {
        self.carrying.abort();
        assert!(self.carrying.await.unwrap_err().is_cancelled());
    }
}

#[tokio::test]
async fn on_a_scratch_server_a_batch_cut_off_is_sent_again_over_another_socket() {
    if server().is_none() {
        return;
    }
    let (db, name) = named_database().await;
    let direct = Kernel::connect(place(&name), Limits::default())
        .await
        .unwrap();
    direct.seed_types(&[]).await.unwrap();
    let on = transcript(&direct).await;
    let wire = Wire::to_server().await;
    let through = Place {
        endpoint: format!("ws://127.0.0.1:{}", wire.port),
        ..place(&name)
    };
    let two_secs = limits(Given {
        call_secs: Some(2),
        ..Given::default()
    });
    let kernel = Kernel::connect(through, two_secs).await.unwrap();
    kernel.write(&on.batch(&kernel, 3)).await.unwrap();
    let batch = on.batch(&kernel, 3);
    wire.cut().await;
    let error = kernel.write(&batch).await.unwrap_err();
    assert_eq!(error.outcome(), Some(Outcome::NotKnown), "{error}");
    direct.write(&batch).await.unwrap();
    assert_eq!(direct.write(&batch).await.unwrap().landed, Landed::Before);
    assert_eq!(seqs(&db).await, [1, 2, 3, 1, 2, 3]);
}

#[tokio::test]
async fn on_a_scratch_server_a_line_too_large_is_refused_and_the_socket_stays_good() {
    if server().is_none() {
        return;
    }
    let (db, name) = named_database().await;
    let kernel = Kernel::connect(place(&name), Limits::default())
        .await
        .unwrap();
    kernel.seed_types(&[]).await.unwrap();
    let on = transcript(&kernel).await;
    let mut message = on.message(1);
    message.raw_text = Some("z".repeat(65 << 20));
    let mut batch = kernel.batch(&on.session, &on.cursor_type, Reached::default());
    batch.push(Line::Message(message));
    let error = kernel.write(&batch).await.unwrap_err();
    assert!(
        matches!(error.failure(), Some(Failure::TooLarge(_))),
        "{error}"
    );
    assert_eq!(error.outcome(), Some(Outcome::NotDone));
    kernel.write(&on.batch(&kernel, 2)).await.unwrap();
    assert_eq!(seqs(&db).await, [1, 2]);
}

#[tokio::test]
async fn on_a_scratch_server_what_the_kernel_refuses_to_send_gets_no_answer() {
    let Some(endpoint) = server() else {
        return;
    };
    let (db, _) = named_database().await;
    assert_eq!(
        db.version().await.unwrap().to_string(),
        "3.1.4",
        "the version of the live instance"
    );
    let nested = |levels: usize| {
        (0..levels).fold(Value::Bool(true), |inner, _| {
            Value::Object(object(&[("k", inner)]))
        })
    };
    let numbers = |count: usize| Value::Array(Array::from(vec![Value::Number(7.into()); count]));
    let row = |raw: Value| -> Vec<Object> {
        vec![object(&[("id", Value::Number(1.into())), ("raw", raw)])]
    };
    // One socket for each that is held, as a caller would fork.
    for (raw, is_answered) in [
        (nested(16), true),
        (nested(17), false),
        (numbers(499_900), true),
        (numbers(500_000), false),
    ] {
        let raw_db = connect(endpoint.as_str()).with_capacity(1).await.unwrap();
        let name = format!("t{}", uuid::Uuid::now_v7().simple());
        raw_db
            .use_ns(name.as_str())
            .use_db(name.as_str())
            .await
            .unwrap();
        let write = raw_db
            .query("INSERT INTO scratch $rows RETURN NONE")
            .bind(("rows", row(raw)));
        let answered = tokio::time::timeout(Duration::from_secs(4), async { write.await }).await;
        assert_eq!(answered.is_ok(), is_answered);
        let alive: Option<i64> = raw_db.query("RETURN 1").await.unwrap().take(0).unwrap();
        assert_eq!(alive, Some(1), "the socket is good after it");
    }
    let kernel = kernel_on(&db, Limits::default()).await;
    transcript(&kernel).await;
    assert_eq!(count(&db, "entity").await, 2);
}
