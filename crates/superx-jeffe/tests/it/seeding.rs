//! Prove 14, the seeding: many programs that start at one moment.

use std::collections::HashSet;
use std::sync::Arc;

use superx_jeffe::value::{RecordId, ToSql};
use superx_jeffe::{Call, Category, Database, Kernel, Limits, MachineClock, MemoryTier, TypeSpec};
use tokio::sync::Barrier;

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

#[tokio::test]
async fn a_seeding_that_makes_no_progress_ends_with_its_error() {
    let db = database().await;
    let gate = Gate::before(Database::from_db(db.clone()));
    let kernel = Kernel::over(
        Arc::new(gate.clone()),
        Limits::default(),
        Box::new(MachineClock),
    )
    .await
    .unwrap();
    gate.counted();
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
