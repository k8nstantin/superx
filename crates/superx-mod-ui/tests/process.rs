//! The UI as a process of its own (#621), on an in-memory substrate and a
//! port and a scratch folder of the test's own: registered, active while it
//! serves, disabled at a stop, and stopped inside its bound while a
//! connection is held open.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use superx_kernel::{Kernel, NodeKind, SCHEMA_DDL};
use superx_mod_ui::daemon::PidFile;
use superx_mod_ui::process::{serve_until, Bounds, Ending};
use superx_mod_ui::{descriptor, MODULE_NAME, PORT_PARAM};

const TEST_PASSWORD: &str = "test-kernel-password-for-mem-engine";

async fn fresh_kernel() -> Kernel {
    let db = surrealdb::engine::any::connect("mem://").await.expect("connect");
    db.use_ns("superx").use_db("kernel").await.expect("use");
    let ddl = SCHEMA_DDL.replace("$SUPERX_KERNEL_PASSWORD", TEST_PASSWORD);
    db.query(ddl).await.expect("ddl").check().expect("ddl ok");
    let kernel = Kernel::from_db(db);
    for t in superx_kernel::REQUIRED_METAMODEL_TYPES {
        kernel.ensure_type_definition(t.uid, t.category, t.memory_tier).await.expect("type");
    }
    kernel
}

/// A scratch folder, removed when dropped, a failed test included.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        Self(std::env::temp_dir().join(format!("superx-ui-process-{}", superx_kernel::types::Uuid::new_v7())))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let removed = std::fs::remove_dir_all(&self.0);
        let gone = removed.is_ok() || !self.0.exists();
        assert!(gone || std::thread::panicking(), "scratch {} not removed: {removed:?}", self.0.display());
    }
}

/// The registry's word for the UI's state.
async fn lifecycle(kernel: &Kernel) -> String {
    let status = kernel.detailed_status(NodeKind::KernelModule, MODULE_NAME).await.expect("read");
    status.expect("registered").lifecycle.short_tag().to_string()
}

/// A kernel whose UI is told a free port of the test's own.
async fn kernel_with_a_port() -> (Kernel, u16) {
    let kernel = fresh_kernel().await;
    let port = std::net::TcpListener::bind("127.0.0.1:0").expect("a free port").local_addr().expect("its address").port();
    let ui = kernel.register_module(&descriptor()).await.expect("register");
    let value = superx_kernel::types::Value::Number(superx_kernel::types::Number::Int(i64::from(port)));
    kernel.set_parameter(ui, PORT_PARAM, value).await.expect("its port");
    (kernel, port)
}

/// Wait, in the test's own time, until `seen` is true.
async fn until(what: &str, seen: impl Fn() -> bool) {
    let waiting = async {
        while !seen() {
            tokio::time::sleep(Duration::from_millis(20)).await; // real-time: a real socket and a real file are waited for
        }
    };
    tokio::time::timeout(Duration::from_secs(30), waiting).await.unwrap_or_else(|_| panic!("{what}: not in time"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn it_is_active_while_it_serves_and_disabled_at_a_stop_with_a_connection_held_open() {
    let (kernel, port) = kernel_with_a_port().await;
    let scratch = Scratch::new();
    let pid_path = scratch.0.join("superx-ui.pid");
    let pid = PidFile::at(pid_path.clone());
    let (asked, stop) = tokio::sync::watch::channel(false);
    let bounds = Bounds { call: Duration::from_secs(10), serve: Duration::from_secs(20), parts: Duration::from_millis(500) };
    let running = {
        let kernel = kernel.clone();
        tokio::spawn(async move { serve_until(&kernel, &pid, stop, bounds, Instant::now()).await })
    };

    // Its pid file is written once it is active, and names this process.
    until("the pid file", || pid_path.exists()).await;
    assert_eq!(std::fs::read_to_string(&pid_path).expect("the pid file"), std::process::id().to_string());
    assert_eq!(lifecycle(&kernel).await, "active");

    // A connection to the live events stays open for as long as it serves.
    let held = tokio::task::spawn_blocking(move || {
        use std::io::{Read as _, Write as _};
        let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).expect("connect");
        write!(stream, "GET /api/events HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n").expect("ask");
        let mut head = [0u8; 12];
        stream.read_exact(&mut head).expect("the answer begins");
        (stream, String::from_utf8_lossy(&head).to_string())
    })
    .await
    .expect("the request ran");
    assert_eq!(held.1, "HTTP/1.1 200", "the live events answer and stay open");

    // A stop is done inside the bound whatever the open connection does.
    let stopped_at = Instant::now();
    asked.send_replace(true);
    let ending = tokio::time::timeout(Duration::from_secs(15), running)
        .await
        .expect("it stops in time")
        .expect("no crash")
        .expect("no error");
    assert!(matches!(ending, Ending::Stopped | Ending::Abandoned), "{ending:?}");
    assert!(stopped_at.elapsed() < bounds.parts + bounds.call, "inside its bound: {:?}", stopped_at.elapsed());
    assert_eq!(lifecycle(&kernel).await, "disabled");
    drop(held);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_port_it_cannot_bind_is_a_failed_start_said_in_the_registry() {
    let (kernel, port) = kernel_with_a_port().await;
    let _taken = std::net::TcpListener::bind(("127.0.0.1", port)).expect("the port, taken first");
    let scratch = Scratch::new();
    let pid_path = scratch.0.join("superx-ui.pid");
    let (_asked, stop) = tokio::sync::watch::channel(false);
    let refused = serve_until(&kernel, &PidFile::at(pid_path.clone()), stop, Bounds::of_the_process(), Instant::now()).await;
    let why = refused.expect_err("it could not start").to_string();
    assert!(why.contains("cannot bind"), "{why}");
    assert!(!pid_path.exists(), "no pid file for a UI that is not running");
    assert_eq!(lifecycle(&kernel).await, "failed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_before_it_serves_starts_nothing() {
    let (kernel, port) = kernel_with_a_port().await;
    let scratch = Scratch::new();
    let pid_path = scratch.0.join("superx-ui.pid");
    let (_asked, stop) = tokio::sync::watch::channel(true);
    let ending = serve_until(&kernel, &PidFile::at(pid_path.clone()), stop, Bounds::of_the_process(), Instant::now()).await;
    assert_eq!(ending.expect("no error"), Ending::BeforeServing);
    assert!(!pid_path.exists());
    std::net::TcpListener::bind(("127.0.0.1", port)).expect("the port was never taken");
}
