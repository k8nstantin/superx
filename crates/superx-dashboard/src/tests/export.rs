use super::*;

fn asked(include: &str, tools: &str, form: &str, only: &str) -> Named {
    let some = |name: &str| (!name.is_empty()).then(|| name.to_string());
    Named {
        include: some(include),
        tools: some(tools),
        form: some(form),
        only: Some(only.to_string()),
    }
}

#[test]
fn every_choice_is_named_and_one_that_is_wrong_is_refused() {
    let chosen = asked("everything", "first", "jsonl", " Big Kite ")
        .choices()
        .unwrap();
    assert_eq!(
        (chosen.include, chosen.tools),
        (Include::Everything, Tools::First)
    );
    assert_eq!(chosen.form, Form::Captured);
    assert_eq!(chosen.only, Words::typed("big kite"));
    let all = asked("conversation", "out", "md", " ").choices().unwrap();
    assert_eq!((all.only, all.only_said), (None, None));
    for (wrong, names) in [
        (asked("", "full", "txt", ""), "include"),
        (asked("all", "full", "txt", ""), "include"),
        (asked("everything", "trimmed", "txt", ""), "tools"),
        (asked("everything", "full", "pdf", ""), "form"),
    ] {
        assert!(wrong.choices().unwrap_err().starts_with(names));
    }
}
