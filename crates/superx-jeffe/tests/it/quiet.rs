//! Prove 16, what a log holds: ids and names, never a line's text; and
//! nothing at all when nothing is wrong.

use std::io::{self, Write};
use std::sync::{Arc, Mutex};

use superx_jeffe::{Call, CursorTypeSpec, Database, Directory, Kernel, Limits, Line, MachineClock};

use crate::common::{at, database, transcript, AGENT, CURSOR, LINE_TEXT, MODULE};
use crate::gate::{Act, Gate};

const ANOTHER_CURSOR: CursorTypeSpec = CursorTypeSpec {
    uid: "cursor_y",
    ..CURSOR
};

/// What was logged.
#[derive(Clone, Default)]
struct Logged(Arc<Mutex<Vec<u8>>>);

impl Write for Logged {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Logged {
    fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }
}

#[tokio::test]
async fn a_failure_is_logged_with_its_next_step_and_never_with_a_line_of_text() {
    let db = database().await;
    let gate = Gate::before(Database::from_db(db));
    let logged = Logged::default();
    let writer = logged.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_env_filter("superx_jeffe=trace")
        .with_writer(move || writer.clone())
        .with_ansi(false)
        .finish();
    // For this thread alone, which is the one this test runs on.
    let _here = tracing::subscriber::set_default(subscriber);

    let kernel = Kernel::over(
        Arc::new(gate.clone()),
        Limits::default(),
        Box::new(MachineClock),
    )
    .await
    .unwrap();
    kernel.seed_types(&[]).await.unwrap();
    let on = transcript(&kernel).await;
    let mut directory = Directory::load(&kernel, MODULE, AGENT).await.unwrap();
    let module = directory.register(&kernel).await.unwrap();
    kernel.write(&on.batch(&kernel, 3)).await.unwrap();
    kernel
        .values(&module, &["attr_module_status"])
        .await
        .unwrap();
    assert_eq!(logged.text(), "", "nothing is wrong, and nothing is said");

    gate.next(Call::Ledger, [Act::Fail]);
    directory.register(&kernel).await.unwrap();
    let said = logged.text();
    assert_eq!(said.lines().count(), 1, "{said}");
    for part in [
        "WARN",
        MODULE.name,
        "the gate refuses it",
        "registers again at its next start",
    ] {
        assert!(said.contains(part), "{part}: {said}");
    }

    gate.time_stands_still();
    gate.next(Call::Write, [Act::Conflict, Act::Conflict]);
    kernel.cursor_type(&ANOTHER_CURSOR).await.unwrap();
    gate.time_goes_on();
    let told = logged.text().replace(&said, "");
    assert_eq!(told.lines().count(), 2, "one for each wait: {told}");
    for part in ["WARN", "cursor_y", "another write came first", "wait_ms="] {
        assert!(
            told.lines().all(|line| line.contains(part)),
            "{part}: {told}"
        );
    }

    // An error is there for its caller to log: it holds no text either.
    let mut wrong = on.message(4);
    wrong.session = on.agent.clone();
    let mut batch = on.batch(&kernel, 3);
    batch.push(Line::Message(wrong));
    batch.reached(at(4));
    let error = kernel.write(&batch).await.unwrap_err();
    for told in [error.to_string(), format!("{error:?}"), logged.text()] {
        assert!(!told.contains(LINE_TEXT), "{told}");
    }
}
