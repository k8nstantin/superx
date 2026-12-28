//! The lines a call puts into a file and takes out of it.

use serde_json::Value as Json;

/// Lines put in and taken out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Edit {
    /// Put in.
    pub added: u64,
    /// Taken out; none when that is not said.
    pub replaced: Option<u64>,
}

/// How many lines a text is.
#[must_use]
pub fn lines_of(text: &str) -> u64 {
    if text.is_empty() {
        0
    } else {
        crate::len64(text.split('\n').count())
    }
}

/// What a call says it puts in and takes out; none for one whose words say
/// neither. They hold the unchanged lines around a change too, so what the
/// agent recorded with the answer goes before.
#[must_use]
pub fn asked(input: &Json) -> Option<Edit> {
    let field = |of: &Json, name: &str| of.get(name).and_then(Json::as_str).map(lines_of);
    if input.get("notebook_path").is_some() {
        let mode = input.get("edit_mode").and_then(Json::as_str);
        let source = field(input, "new_source").or(mode.map(|_| 0))?;
        return Some(Edit {
            added: if mode == Some("delete") { 0 } else { source },
            // The text a cell held before is not in the call.
            replaced: (mode == Some("insert")).then_some(0),
        });
    }
    if let Some(added) = field(input, "content").or_else(|| field(input, "new_string")) {
        return Some(Edit {
            added,
            replaced: Some(field(input, "old_string").unwrap_or(0)),
        });
    }
    let edits = input.get("edits")?.as_array()?;
    let sum = |name: &str| edits.iter().filter_map(|edit| field(edit, name)).sum();
    Some(Edit {
        added: sum("new_string"),
        replaced: Some(sum("old_string")),
    })
}

/// What the agent recorded with a call's answer that the call changed: its
/// `toolUseResult`. A new file has no diff: all of it is put in.
#[must_use]
pub fn recorded(result: &Json) -> Option<Edit> {
    let hunks = result.get("structuredPatch")?.as_array()?;
    let lines = hunks
        .iter()
        .filter_map(|hunk| hunk.get("lines")?.as_array());
    let lines: Vec<&str> = lines.flatten().filter_map(Json::as_str).collect();
    let count = |sign: char| lines.iter().filter(|line| line.starts_with(sign)).count();
    let is_new = result.get("type").and_then(Json::as_str) == Some("create");
    let whole = is_new.then(|| result.get("content").and_then(Json::as_str));
    Some(Edit {
        added: whole
            .flatten()
            .map_or_else(|| crate::len64(count('+')), lines_of),
        replaced: Some(crate::len64(count('-'))),
    })
}
