//! Proves 7 to 12: batches, sent again and again, weighed, and whole.

use std::sync::Arc;

use chrono::{DateTime, Utc};
use superx_jeffe::value::{Array, Object, ToSql, Value};
use superx_jeffe::{
    parsed_copy, Call, Database, Failure, Given, Kernel, Landed, Limits, Line, MachineClock,
    NewEvent, NoCopy, Outcome, Pushed, Reached, MOST_LEVELS,
};

use crate::common::{
    at, count, database, field, kernel_on, limits, object, rows, seqs, text, transcript, LINE_TEXT,
};
use crate::gate::{Act, Gate};

#[tokio::test]
async fn a_batch_with_one_row_the_engine_refuses_writes_nothing_and_says_why() {
    let db = database().await;
    let kernel = kernel_on(&db, Limits::default()).await;
    let on = transcript(&kernel).await;
    let mut batch = on.batch(&kernel, 5);
    // A message whose session is an agent.
    let mut wrong = on.message(6);
    wrong.session = on.agent.clone();
    batch.push(Line::Message(wrong));
    batch.reached(at(6));
    let error = kernel.write(&batch).await.unwrap_err();
    assert_eq!(error.outcome(), Some(Outcome::NotDone));
    assert!(error.failure().unwrap().is_final());
    let said = error.to_string();
    assert!(
        said.contains("node_session") && said.contains(&on.agent.to_sql()),
        "the engine's reason: {said}"
    );
    assert_eq!(
        (count(&db, "message").await, count(&db, "cursor").await),
        (0, 0)
    );
}

#[tokio::test]
async fn a_batch_sent_again_lands_once_whatever_became_of_the_first_try() {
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
    let on = transcript(&kernel).await;
    let mut lines = 0;
    for (act, landed) in [(Act::LoseAnswer, Landed::Before), (Act::Hold, Landed::Now)] {
        let batch = on.batch(&kernel, 20);
        gate.next(Call::Write, [act]);
        let error = kernel.write(&batch).await.unwrap_err();
        tokio::time::resume();
        assert_eq!(error.outcome(), Some(Outcome::NotKnown));
        let sent_again = Utc::now();
        let written = kernel.write(&batch).await.unwrap();
        assert_eq!((written.landed, written.rows), (landed, 20));
        assert_eq!(kernel.write(&batch).await.unwrap().landed, Landed::Before);
        lines += 20;
        assert_eq!(count(&db, "message").await, lines);
        // The interface looks for a row by its id and its time: written by the
        // second try, both are the second try's.
        let last = rows(&db, "message").await.pop().unwrap();
        let written_at: DateTime<Utc> = last
            .get("valid_from")
            .unwrap()
            .clone()
            .into_datetime()
            .unwrap()
            .into();
        assert_eq!(written_at > sent_again, landed == Landed::Now);
    }
    assert_eq!(count(&db, "cursor").await, 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_batch_sent_twice_at_once_lands_once() {
    let db = database().await;
    let kernel = kernel_on(&db, Limits::default()).await;
    let other = kernel.fork().await.unwrap();
    let on = transcript(&kernel).await;
    for round in 1..=25 {
        let batch = on.batch(&kernel, 10);
        let (one, two) = tokio::join!(kernel.write(&batch), other.write(&batch));
        let now = [&one, &two]
            .into_iter()
            .filter(|w| matches!(w, Ok(w) if w.landed == Landed::Now))
            .count();
        for error in [one, two].into_iter().filter_map(Result::err) {
            assert!(
                matches!(error.failure(), Some(Failure::Conflict)),
                "{error}"
            );
        }
        assert!(now <= 1);
        assert_eq!(
            kernel.write(&batch).await.unwrap().landed,
            if now == 1 {
                Landed::Before
            } else {
                Landed::Now
            }
        );
        assert_eq!(
            (count(&db, "message").await, count(&db, "cursor").await),
            (round * 10, round)
        );
    }
}

#[tokio::test]
async fn rows_come_back_from_the_index_of_time_in_the_order_they_were_written() {
    /// A clock of whole milliseconds that moves once every hundred looks.
    struct Coarse(std::sync::atomic::AtomicI64);
    impl superx_jeffe::Clock for Coarse {
        fn now(&self) -> DateTime<Utc> {
            let look = self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            DateTime::from_timestamp_millis(1_790_000_000_000 + look / 100).unwrap()
        }
    }
    let db = database().await;
    let clock = Box::new(Coarse(0.into()));
    let kernel = Kernel::over(
        Arc::new(Database::from_db(db.clone())),
        Limits::default(),
        clock,
    )
    .await
    .unwrap();
    kernel.seed_types(&[]).await.unwrap();
    let on = transcript(&kernel).await;
    kernel.write(&on.batch(&kernel, 500)).await.unwrap();
    let by_time: Vec<i64> = db
        .query("SELECT seq, valid_from FROM message WHERE session = $of ORDER BY valid_from ASC LIMIT 1000")
        .bind(("of", on.session.clone()))
        .await
        .unwrap()
        .take("seq")
        .unwrap();
    assert_eq!(by_time, (1..=500).collect::<Vec<i64>>());
    assert_eq!(seqs(&db).await, by_time, "and by id the same");
}

fn nested(levels: usize) -> Object {
    let Value::Object(object) = (0..levels).fold(Value::Bool(true), |inner, _| {
        Value::Object(object(&[("k", inner)]))
    }) else {
        panic!("at least one level")
    };
    object
}

#[tokio::test]
async fn what_the_engine_takes_is_written_and_one_over_is_not_sent() {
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
    let on = transcript(&kernel).await;
    gate.counted();
    let write = |raw: Object| {
        let mut message = on.message(1);
        message.raw = Some(raw);
        let mut batch = kernel.batch(&on.session, &on.cursor_type, Reached::default());
        batch.push(Line::Message(message));
        let kernel = kernel.clone();
        async move { kernel.write(&batch).await }
    };
    write(nested(16)).await.unwrap();
    // The parts of the rest of the write are about 300.
    let numbers = |count: usize| {
        object(&[(
            "n",
            Value::Array(Array::from(vec![Value::Number(7.into()); count])),
        )])
    };
    write(numbers(499_800)).await.unwrap();
    assert_eq!(gate.counted(), [("write".to_string(), 2)]);

    let error = write(nested(17)).await.unwrap_err();
    assert!(
        matches!(
            error.failure(),
            Some(Failure::TooDeep {
                levels: 17,
                most: 16,
                ..
            })
        ),
        "{error}"
    );
    assert!(
        error.to_string().contains("message:"),
        "it names the row: {error}"
    );
    let error = write(numbers(500_000)).await.unwrap_err();
    assert!(
        matches!(error.failure(), Some(Failure::TooManyParts { .. })),
        "{error}"
    );
    assert_eq!(gate.counted(), [], "nothing was sent");
    assert_eq!(count(&db, "message").await, 2);
}

#[tokio::test]
async fn a_batch_is_full_at_each_of_its_limits_and_gives_the_line_back() {
    let db = database().await;
    let small = |given| kernel_on(&db, limits(given));
    let by_rows = small(Given {
        batch_rows: Some(3),
        ..Given::default()
    })
    .await;
    let on = transcript(&by_rows).await;
    let by_bytes = small(Given {
        batch_bytes: Some(20_000),
        ..Given::default()
    })
    .await;
    let by_parts = small(Given {
        batch_parts: Some(300),
        ..Given::default()
    })
    .await;
    for (kernel, most) in [(by_rows, 3), (by_bytes, 5), (by_parts, 4)] {
        let mut batch = kernel.batch(&on.session, &on.cursor_type, Reached::default());
        assert!(batch.is_empty());
        let mut taken = 0;
        let back = loop_until_full(&mut batch, &on, &mut taken);
        assert_eq!(taken, most);
        let Line::Message(back) = back else {
            panic!("the line itself")
        };
        assert_eq!(
            (back.seq, back.content),
            (Some(taken + 1), format!("{LINE_TEXT} {}", taken + 1))
        );
        assert_eq!(
            kernel.write(&batch).await.unwrap().rows,
            usize::try_from(taken).unwrap()
        );
        // The next batch takes it.
        let mut next = kernel.batch(&on.session, &on.cursor_type, at(taken));
        assert!(matches!(
            next.push(Line::Message(on.message(taken + 1))),
            Pushed::Taken
        ));
    }
}

fn loop_until_full(
    batch: &mut superx_jeffe::Batch,
    on: &crate::common::Transcript,
    taken: &mut i64,
) -> Line {
    for seq in 1..100 {
        match batch.push(on.line(seq)) {
            Pushed::Taken => *taken = seq,
            Pushed::Full(back) => return *back,
        }
    }
    panic!("a batch that is never full")
}

#[tokio::test]
async fn a_line_larger_than_a_batch_goes_alone_and_whole() {
    let db = database().await;
    let kernel = kernel_on(&db, Limits::default()).await;
    let on = transcript(&kernel).await;
    // Six million bytes, 23 levels deep: the longest and the deepest of the
    // transcripts there are. No copy, and the text whole.
    let deep = (0..23).fold(
        serde_json::json!("x".repeat(6_000_000)),
        |inner, _| serde_json::json!({ "k": inner }),
    );
    let written = deep.to_string();
    assert_eq!(
        parsed_copy(&deep, MOST_LEVELS, written.len()),
        Err(NoCopy::TooDeep { levels: 15 })
    );
    let mut long = on.message(1);
    long.raw = None;
    long.raw_text = Some(written.clone());
    // And one of twenty million, over a batch's bytes, held twice.
    let mut huge = on.message(2);
    huge.raw = Some(object(&[("t", text(&"y".repeat(20_000_000)))]));
    huge.raw_text = Some("y".repeat(20_000_000));
    for message in [long, huge] {
        let mut batch = kernel.batch(&on.session, &on.cursor_type, Reached::default());
        assert!(matches!(batch.push(Line::Message(message)), Pushed::Taken));
        assert_eq!(kernel.write(&batch).await.unwrap().landed, Landed::Now);
    }
    let there = rows(&db, "message").await;
    assert_eq!(there[0].get("raw_text"), Some(&Value::String(written)));
    assert_eq!(field(&there[0], "raw"), "");
    assert_eq!(
        there[1]
            .get("raw_text")
            .unwrap()
            .clone()
            .into_string()
            .unwrap()
            .len(),
        20_000_000
    );
}

#[tokio::test]
async fn a_copy_at_the_level_limit_is_written_inside_an_event_too() {
    let db = database().await;
    let kernel = kernel_on(&db, Limits::default()).await;
    let on = transcript(&kernel).await;
    let line = (0..15).fold(
        serde_json::json!(1),
        |inner, _| serde_json::json!({ "k": inner }),
    );
    let copy = parsed_copy(&line, MOST_LEVELS, 100).unwrap();
    let mut batch = kernel.batch(&on.session, &on.cursor_type, Reached::default());
    batch.push(Line::Event(NewEvent {
        event: "transcript_event".into(),
        payload: object(&[("line", Value::Object(copy.clone()))]),
        subject: Some(on.session.clone()),
        agent: Some(on.agent.clone()),
    }));
    kernel.write(&batch).await.unwrap();
    let event = rows(&db, "telemetry_stream").await.pop().unwrap();
    assert_eq!(
        event.get("payload"),
        Some(&Value::Object(object(&[("line", Value::Object(copy))])))
    );
}
