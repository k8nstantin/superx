//! Prove 14, the seeding: many programs that start at one moment.

use std::collections::HashSet;
use std::sync::Arc;

use superx_jeffe::value::{RecordId, ToSql};
use superx_jeffe::{
    Call, Category, Database, Failure, Kernel, Limits, MachineClock, MemoryTier, TypeSpec,
};
use surrealdb::engine::any::Any;
use surrealdb::Surreal;
use tokio::sync::Barrier;
use tokio::time::{Duration, Instant};

use crate::common::{count, database, field, rows, CURSOR};
use crate::gate::{Act, Gate};

const fn own(uid: &'static str) -> TypeSpec {
    TypeSpec {
        uid,
        category: Category::Attribute,
        memory_tier: MemoryTier::Working,
    }
}

/// Two types of its own for each program, and one it shares with its neighbour.
const OWN: [[TypeSpec; 3]; 8] = [
    [own("attr_a1"), own("attr_a2"), own("attr_ab")],
    [own("attr_b1"), own("attr_b2"), own("attr_ab")],
    [own("attr_c1"), own("attr_c2"), own("attr_cd")],
    [own("attr_d1"), own("attr_d2"), own("attr_cd")],
    [own("attr_e1"), own("attr_e2"), own("attr_ef")],
    [own("attr_f1"), own("attr_f2"), own("attr_ef")],
    [own("attr_g1"), own("attr_g2"), own("attr_gh")],
    [own("attr_h1"), own("attr_h2"), own("attr_gh")],
];

/// What a program does first: its types, then its cursor type.
async fn start_up(kernel: Kernel, types: [TypeSpec; 3], start: Arc<Barrier>) -> RecordId {
    start.wait().await;
    kernel.seed_types(&types).await.unwrap();
    kernel.cursor_type(&CURSOR).await.unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn eight_programs_that_start_at_one_moment_all_have_their_types() {
    for _ in 0..5 {
        let db = database().await;
        let start = Arc::new(Barrier::new(OWN.len()));
        let mut programs = Vec::new();
        for types in OWN {
            // Each its own kernel, holding nothing of the others.
            let kernel = Kernel::from_db(db.clone(), Limits::default())
                .await
                .unwrap();
            let start = Arc::clone(&start);
            programs.push(tokio::spawn(start_up(kernel, types, start)));
        }
        let mut cursor_types = HashSet::new();
        for program in programs {
            cursor_types.insert(program.await.unwrap().to_sql());
        }
        assert_eq!(cursor_types.len(), 1);
        let uids: Vec<String> = rows(&db, "type_definition")
            .await
            .iter()
            .map(|row| field(row, "uid"))
            .collect();
        assert_eq!(uids.len(), 11 + 16 + 4);
        assert_eq!(
            uids.iter().collect::<HashSet<_>>().len(),
            uids.len(),
            "each once"
        );
        assert_eq!(count(&db, "cursor_type").await, 1);
    }
}

/// A kernel behind a gate, no type made yet.
async fn gated(db: &Surreal<Any>) -> (Kernel, Gate) {
    let gate = Gate::before(Database::from_db(db.clone()));
    let kernel = Kernel::over(
        Arc::new(gate.clone()),
        Limits::default(),
        Box::new(MachineClock),
    )
    .await
    .unwrap();
    gate.counted();
    (kernel, gate)
}

#[tokio::test]
async fn a_seeding_that_is_refused_for_its_own_sake_ends_with_its_error_at_once() {
    let db = database().await;
    let (kernel, gate) = gated(&db).await;
    gate.next(Call::Write, [Act::Fail]);
    let error = kernel.seed_types(&[]).await.unwrap_err();
    assert!(error.to_string().contains("the gate refuses it"), "{error}");
    assert_eq!(
        gate.counted(),
        [("types_named".to_string(), 2), ("write".to_string(), 1)]
    );
    // Made in the end, and once made no call is needed.
    kernel.seed_types(&OWN[0]).await.unwrap();
    gate.counted();
    kernel.seed_types(&OWN[0]).await.unwrap();
    assert_eq!(gate.counted(), []);
}

#[tokio::test]
async fn a_seeding_that_loses_to_another_write_waits_and_makes_its_types() {
    let db = database().await;
    let (kernel, gate) = gated(&db).await;
    gate.time_stands_still();
    gate.next(Call::Write, [Act::Conflict, Act::Conflict]);
    let start = Instant::now();
    kernel.seed_types(&OWN[0]).await.unwrap();
    assert!(start.elapsed() >= Duration::from_secs(2), "one second each");
    // Read at first, and before and after each wait.
    assert_eq!(
        gate.counted(),
        [("types_named".to_string(), 5), ("write".to_string(), 3)]
    );

    gate.next(Call::Write, [Act::Conflict]);
    let start = Instant::now();
    kernel.cursor_type(&CURSOR).await.unwrap();
    assert!(start.elapsed() >= Duration::from_secs(1));
    assert_eq!(
        gate.counted(),
        [("cursor_type".to_string(), 3), ("write".to_string(), 2)]
    );
    gate.time_goes_on();
    assert_eq!(count(&db, "type_definition").await, 11 + 3);
    assert_eq!(count(&db, "cursor_type").await, 1);
}

#[tokio::test]
async fn a_seeding_that_loses_every_time_ends_when_no_wait_is_left() {
    let db = database().await;
    let (kernel, gate) = gated(&db).await;
    gate.time_stands_still();
    for reads in ["types_named", "cursor_type"] {
        gate.next(Call::Write, [Act::Conflict; 11]);
        let start = Instant::now();
        let error = match reads {
            "types_named" => kernel.seed_types(&[]).await.unwrap_err(),
            _ => kernel.cursor_type(&CURSOR).await.unwrap_err(),
        };
        assert!(
            matches!(error.failure(), Some(Failure::Conflict)),
            "{error}"
        );
        assert!(
            start.elapsed() > Duration::from_secs(9),
            "less than a wait was left"
        );
        let counted = gate.counted();
        let [(read, read_times), (write, writes)] = counted.as_slice() else {
            panic!("{counted:?}")
        };
        assert_eq!((read.as_str(), write.as_str()), (reads, "write"));
        assert!((5..=11).contains(writes), "{writes} writes in 10 s");
        assert_eq!(*read_times, 2 * writes, "one before each write, one after");
        gate.forget();
    }
    gate.time_goes_on();
    assert_eq!(count(&db, "type_definition").await, 0);
    assert_eq!(count(&db, "cursor_type").await, 0);
}
