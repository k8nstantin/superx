//! Prove 13: values and positions.

use std::sync::Arc;

use superx_jeffe::value::Value;
use superx_jeffe::{Database, Directory, Given, Kernel, KernelError, Limits, MachineClock};

use crate::common::{
    at, database, kernel_on, limits, object, session_name, text, transcript, AGENT, MODULE,
};
use crate::gate::Gate;

#[tokio::test]
async fn the_newest_value_holds_and_one_never_set_is_absent() {
    let db = database().await;
    let kernel = kernel_on(&db, Limits::default()).await;
    let module = Directory::load(&kernel, MODULE, AGENT)
        .await
        .unwrap()
        .register(&kernel)
        .await
        .unwrap();
    for value in [text("first"), Value::Bool(false), text("last")] {
        kernel.set_value(&module, "attr_x", value).await.unwrap();
    }
    kernel
        .set_value(&module, "attr_y", Value::Number(2.into()))
        .await
        .unwrap();
    // A second program that never saw the types made.
    let other = Kernel::from_db(db.clone(), Limits::default())
        .await
        .unwrap();
    for kernel in [&kernel, &other] {
        let names = [
            "attr_x",
            "attr_y",
            "attr_module_status",
            "attr_agent_descriptor",
            "attr_nobody_made",
        ];
        let held = kernel.values(&module, &names).await.unwrap();
        assert_eq!(held.len(), 3);
        assert_eq!(held["attr_x"], text("last"));
        assert_eq!(held["attr_y"], Value::Number(2.into()));
        assert_eq!(held["attr_module_status"], text("enabled"));
    }
    assert!(kernel.values(&module, &[]).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_value_of_the_wrong_shape_is_an_error_that_names_it() {
    let db = database().await;
    let kernel = kernel_on(&db, Limits::default()).await;
    let module = Directory::load(&kernel, MODULE, AGENT)
        .await
        .unwrap()
        .register(&kernel)
        .await
        .unwrap();
    // The descriptor is a row that is no value.
    let error = kernel
        .values(&module, &["attr_module_descriptor"])
        .await
        .unwrap_err();
    assert!(
        matches!(&error, KernelError::WrongShape { on, .. } if on.starts_with("attr_module_descriptor of ")),
        "{error}"
    );
    assert_eq!(error.outcome(), None);
}

#[tokio::test]
async fn the_newest_position_of_each_of_many_sessions_in_the_order_asked() {
    let db = database().await;
    let gate = Gate::before(Database::from_db(db.clone()));
    let limits = limits(Given {
        read_items: Some(4),
        batch_rows: Some(9),
        ..Given::default()
    });
    let kernel = Kernel::over(Arc::new(gate.clone()), limits, Box::new(MachineClock))
        .await
        .unwrap();
    kernel.seed_types(&[]).await.unwrap();
    let on = transcript(&kernel).await;
    let mut directory = Directory::load(&kernel, MODULE, AGENT).await.unwrap();
    gate.counted();
    let names: Vec<_> = (0..10).map(|n| session_name(&format!("p{n}"))).collect();
    let sessions = directory.sessions(&kernel, &names).await.unwrap();
    assert_eq!(
        gate.counted(),
        [("write".to_string(), 4)],
        "three sessions a write of nine rows"
    );
    // The last has no position; the others are moved twice.
    for turn in [1, 2] {
        for (n, session) in (0..9).zip(&sessions) {
            let batch = kernel.batch(session, &on.cursor_type, at(turn * 100 + n));
            kernel.write(&batch).await.unwrap();
        }
    }
    gate.counted();
    let positions = kernel.positions(&on.cursor_type, &sessions).await.unwrap();
    assert_eq!(gate.counted(), [("positions".to_string(), 3)]);
    assert_eq!(positions.len(), 10);
    for (n, (session, position)) in sessions.iter().zip(&positions).enumerate().take(9) {
        let position = position.as_ref().unwrap();
        assert_eq!(&position.subject, session);
        let place = 200 + i64::try_from(n).unwrap();
        assert_eq!(
            position.last_processed.as_deref(),
            Some(place.to_string().as_str())
        );
        assert_eq!(
            position.metadata,
            Some(object(&[("line", Value::Number(place.into()))]))
        );
    }
    assert!(positions[9].is_none());
    assert!(kernel
        .positions(&on.cursor_type, &[])
        .await
        .unwrap()
        .is_empty());
}
