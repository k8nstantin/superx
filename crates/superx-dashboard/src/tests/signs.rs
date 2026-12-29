use super::*;
use crate::made::fallbacks;

fn heard(text: &str) -> Heard {
    Heard::of(text, &fallbacks().signs)
}

fn gate(name: &str) -> Gate {
    let gates = fallbacks().signs.gates;
    gates.into_iter().find(|gate| gate.name == name).unwrap()
}

#[test]
fn a_gate_passed_only_when_its_answer_says_so_and_nothing_failed() {
    let ok = "test result: ok. 3 passed; 0 failed";
    assert_eq!(heard(ok).gates, ["test".into()]);
    let one_failed = format!("{ok}\ntest result: FAILED. 1 passed; 1 failed");
    assert!(heard(&one_failed).gates.is_empty());
    assert_eq!(heard("    Finished in 2 s").gates, ["lint".into()]);
}

#[test]
fn a_gate_is_run_by_its_program_or_by_what_the_command_holds() {
    let run = |name: &str, command: &str| gate(name).is_run_by(&Shell::of(command, None), command);
    assert!(run("test", "cd /w/kite && cargo test --all"));
    assert!(!run("test", "cargo build"));
    assert!(run("audit", "python3 tools/skill_audit.py"));
}

#[test]
fn errors_of_a_compiler_and_a_credential_are_heard() {
    let text = "error[E0308]: mismatched types\n  a.ts(1,2): error TS2322: no\nerror: other";
    assert_eq!(heard(text).compile_errors, 2);
    assert!(!heard(text).has_secret);
    let key = format!("key AKIA{}", "A1".repeat(8));
    let told = heard(&key);
    assert!(told.has_secret);
    assert_eq!(told.bytes, 24);
}
