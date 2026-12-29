use super::*;
use serde_json::json;

fn said(form: Form, tools: Tools, piece: &Piece) -> String {
    let beside = Beside {
        thought_ms: Some(5_700),
        permission: Some("allow".to_string()),
    };
    let writing = Writing {
        form,
        tools,
        tool_lines: 2,
        beside: &beside,
    };
    writing.piece(piece)
}

fn result(text: &str) -> Piece {
    Piece::Result {
        name: Some("Bash".into()),
        id: Some("c1".into()),
        is_error: Some(true),
        more: None,
        parts: vec![Given::Text(text.into())],
    }
}

#[test]
fn a_call_and_what_it_gave_are_written_as_the_choice_says() {
    let given = result("a\nb\nc\nd\n");
    let text = |tools| said(Form::Text, tools, &given);
    let head = "    tool result Bash (for c1), error, permission: allow:\n";
    assert_eq!(
        text(Tools::Full),
        format!("{head}        a\n        b\n        c\n        d\n")
    );
    assert_eq!(
        text(Tools::First),
        format!("{head}        a\n        b\n        … 2 more lines\n")
    );
    assert_eq!(
        text(Tools::Out),
        format!("{head}        (output left out, 4 lines)\n")
    );
    let markdown = |tools| said(Form::Markdown, tools, &given);
    let head = "**tool result** `Bash` · for `c1` · error · permission: allow\n\n";
    assert_eq!(
        markdown(Tools::Full),
        format!("{head}```text\na\nb\nc\nd\n```\n\n")
    );
    assert_eq!(
        markdown(Tools::First),
        format!("{head}```text\na\nb\n```\n*… 2 more lines*\n\n")
    );
    assert_eq!(
        markdown(Tools::Out),
        format!("{head}*(output left out, 4 lines)*\n\n")
    );
}

#[test]
fn an_input_is_its_json_and_what_is_empty_is_said_to_be() {
    let call = Piece::Call {
        name: "Bash".into(),
        id: Some("c1".into()),
        more: None,
        input: json!({ "command": "ls" }),
    };
    assert_eq!(
        said(Form::Text, Tools::Full, &call),
        "    tool call Bash (c1):\n        {\n          \"command\": \"ls\"\n        }\n"
    );
    assert_eq!(
        said(Form::Markdown, Tools::Out, &call),
        "**tool call** `Bash` · `c1`\n\n*(input left out, 3 lines)*\n\n"
    );
    assert!(said(Form::Text, Tools::Full, &result("")).ends_with("        (empty output)\n"));
    assert!(said(Form::Markdown, Tools::Full, &result("")).ends_with("*(empty output)*\n\n"));
}

#[test]
fn thinking_says_how_long_it_took_and_when_its_text_was_not_written() {
    let text = |text: &str| said(Form::Text, Tools::Full, &Piece::Thinking(text.into()));
    assert_eq!(
        text("a\n\nb"),
        "    thinking · 5.7 s:\n        a\n\n        b\n"
    );
    assert!(text("").ends_with("(no thinking text in the transcript)\n"));
    let markdown = |text: &str| said(Form::Markdown, Tools::Full, &Piece::Thinking(text.into()));
    assert_eq!(
        markdown("a\n\nb"),
        "**thinking** · 5.7 s\n\n> a\n>\n> b\n\n"
    );
    assert!(markdown("").ends_with("> *(no thinking text in the transcript)*\n\n"));
}

#[test]
fn a_text_of_the_program_cannot_end_the_fence_around_it() {
    let program = Piece::Verbatim("# a\n````\nb".into());
    let markdown = said(Form::Markdown, Tools::Full, &program);
    assert_eq!(markdown, "`````text\n# a\n````\nb\n`````\n\n");
    let own = Piece::Text("**b**".into());
    assert_eq!(said(Form::Markdown, Tools::Full, &own), "**b**\n\n");
    assert_eq!(said(Form::Text, Tools::Full, &own), "    **b**\n");
}

#[test]
fn what_the_program_keeps_of_a_tool_obeys_the_choice_and_a_record_is_one_line() {
    let kept = Piece::Tool {
        label: "toolUseResult".into(),
        json: json!({ "a": 1, "b": 2 }),
    };
    let text = |tools| said(Form::Text, tools, &kept);
    let whole =
        "    toolUseResult:\n        {\n          \"a\": 1,\n          \"b\": 2\n        }\n";
    assert_eq!(text(Tools::Full), whole);
    assert!(text(Tools::First).ends_with("\"a\": 1,\n        … 2 more lines\n"));
    let out = "    toolUseResult:\n        (toolUseResult left out, 4 lines)\n";
    assert_eq!(text(Tools::Out), out);
    let markdown = said(Form::Markdown, Tools::Full, &kept);
    assert!(markdown.starts_with("**toolUseResult**\n\n```json\n{\n  \"a\": 1,"));
    let record = Piece::Record(json!({ "uuid": "u" }));
    let said = |form| said(form, Tools::Out, &record);
    assert_eq!(said(Form::Text), "    record: {\"uuid\":\"u\"}\n");
    assert_eq!(
        said(Form::Markdown),
        "**record**\n\n```json\n{\"uuid\":\"u\"}\n```\n\n"
    );
}
