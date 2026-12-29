//! How a piece is written, as plain text and as Markdown.
//!
//! Written from `txt_piece` and `md_piece` of
//! crates/superx-mod-ui/src/export.rs on 2026-12-28.

use serde_json::Value as Json;

use super::marks::Beside;
use super::pieces::{Given, Piece};
use super::words::{code, fence, indented, lines_of, lines_said, pretty, took};
use super::{Form, Tools};

/// How the pieces of one line are written.
#[derive(Debug, Clone, Copy)]
pub(super) struct Writing<'w> {
    pub(super) form: Form,
    pub(super) tools: Tools,
    /// How many lines the choice "first lines" keeps.
    pub(super) tool_lines: usize,
    /// What the line records beside its pieces.
    pub(super) beside: &'w Beside,
}

/// What an input or an output is written as.
struct Kept {
    /// Those of its lines that are kept.
    text: String,
    /// How many more there are.
    more: usize,
}

impl Writing<'_> {
    /// A piece as text.
    pub(super) fn piece(&self, piece: &Piece) -> String {
        match self.form {
            Form::Markdown => self.markdown(piece),
            // A line as it was captured is written whole, without its pieces.
            Form::Text | Form::Captured => self.text(piece),
        }
    }

    /// `text` as the choice keeps it; none when it is left out.
    fn kept(&self, text: &str) -> Option<Kept> {
        let lines = lines_of(text);
        let most = match self.tools {
            Tools::Full => lines.len(),
            Tools::First => self.tool_lines.min(lines.len()),
            Tools::Out => return None,
        };
        let more = lines.len().saturating_sub(most);
        if more == 0 {
            // Whole, to its last byte.
            let text = text.to_string();
            return Some(Kept { text, more });
        }
        let text = lines.into_iter().take(most).collect::<Vec<_>>().join("\n");
        Some(Kept { text, more })
    }

    fn text(&self, piece: &Piece) -> String {
        match piece {
            Piece::Text(text) | Piece::Verbatim(text) => indented(text, 4),
            Piece::Thinking(text) => {
                let head = format!("    {}:\n", self.thinking("thinking"));
                if text.is_empty() {
                    head + "        (no thinking text in the transcript)\n"
                } else {
                    head + &indented(text, 8)
                }
            }
            Piece::Call {
                name,
                id,
                more,
                input,
            } => {
                let mut head = format!("    tool call {name}");
                push(&mut head, id.as_ref(), |id| format!(" ({id})"));
                push(&mut head, more.as_ref(), |more| format!(" {more}"));
                head + ":\n" + &self.text_of(&pretty(input), "input")
            }
            Piece::Result {
                name,
                id,
                is_error,
                more,
                parts,
            } => {
                let mut head = "    tool result".to_string();
                push(&mut head, name.as_ref(), |name| format!(" {name}"));
                push(&mut head, id.as_ref(), |id| format!(" (for {id})"));
                push(&mut head, is_error.as_ref(), |is| {
                    format!(", {}", ended(*is))
                });
                push(&mut head, more.as_ref(), |more| format!(" {more}"));
                let permission = self.beside.permission.as_ref();
                push(&mut head, permission, |said| {
                    format!(", permission: {said}")
                });
                head + ":\n" + &self.text_parts(parts)
            }
            Piece::Note(note) => format!("    [{note}]\n"),
            Piece::Other { label, json } => {
                format!("    {label}:\n{}", indented(&pretty(json), 8))
            }
            Piece::Tool { label, json } => {
                format!("    {label}:\n{}", self.text_of(&pretty(json), label))
            }
            Piece::File { text, is_text } => {
                let label = content(*is_text);
                format!("    {label}:\n{}", self.text_of(text, label))
            }
            Piece::Record(json) => format!("    record: {json}\n"),
        }
    }

    fn text_of(&self, text: &str, what: &str) -> String {
        let Some(kept) = self.kept(text) else {
            let lines = lines_said(lines_of(text).len());
            return format!("        ({what} left out, {lines})\n");
        };
        if text.is_empty() {
            return format!("        (empty {what})\n");
        }
        let more = match kept.more {
            0 => String::new(),
            n => format!("        … {}\n", more_lines(n)),
        };
        indented(&kept.text, 8) + &more
    }

    fn text_parts(&self, parts: &[Given]) -> String {
        if self.tools == Tools::Out {
            return format!("        (output left out, {})\n", counted(parts));
        }
        if parts.is_empty() {
            return "        (empty)\n".to_string();
        }
        let part = |part: &Given| match part {
            Given::Text(text) => self.text_of(text, "output"),
            Given::Note(note) => format!("        [{note}]\n"),
            Given::Json(json) => self.text_of(&pretty(json), "output"),
        };
        parts.iter().map(part).collect()
    }

    fn markdown(&self, piece: &Piece) -> String {
        match piece {
            Piece::Text(text) => format!("{text}\n\n"),
            Piece::Thinking(text) => {
                let head = self.thinking("**thinking**") + "\n\n";
                if text.is_empty() {
                    return head + "> *(no thinking text in the transcript)*\n\n";
                }
                let quoted = lines_of(text).into_iter().map(|line| match line {
                    "" => ">\n".to_string(),
                    line => format!("> {line}\n"),
                });
                head + &quoted.collect::<String>() + "\n"
            }
            Piece::Call {
                name,
                id,
                more,
                input,
            } => {
                let mut head = format!("**tool call** {}", code(name));
                push(&mut head, id.as_ref(), |id| format!(" · {}", code(id)));
                push(&mut head, more.as_ref(), in_code);
                head + "\n\n" + &self.markdown_of(&pretty(input), "json", "input")
            }
            Piece::Result {
                name,
                id,
                is_error,
                more,
                parts,
            } => {
                let mut said: Vec<String> = name.iter().map(|name| code(name)).collect();
                said.extend(id.iter().map(|id| format!("for {}", code(id))));
                let mut head = format!("**tool result** {}", said.join(" · "));
                push(&mut head, is_error.as_ref(), |is| {
                    format!(" · {}", ended(*is))
                });
                push(&mut head, more.as_ref(), in_code);
                let permission = self.beside.permission.as_ref();
                push(&mut head, permission, |said| {
                    format!(" · permission: {said}")
                });
                head + "\n\n" + &self.markdown_parts(parts)
            }
            Piece::Note(note) => format!("*{note}*\n\n"),
            Piece::Verbatim(text) => fenced(text, "text") + "\n",
            Piece::Other { label, json } => {
                format!("**{label}**\n\n{}\n", fenced(&pretty(json), "json"))
            }
            Piece::Tool { label, json } => {
                let held = self.markdown_of(&pretty(json), "json", label);
                format!("**{label}**\n\n{held}")
            }
            Piece::File { text, is_text } => self.markdown_file(text, content(*is_text)),
            Piece::Record(json) => {
                format!("**record**\n\n{}\n", fenced(&json.to_string(), "json"))
            }
        }
    }

    fn markdown_file(&self, text: &str, label: &str) -> String {
        format!("**{label}**\n\n{}", self.markdown_of(text, "text", label))
    }

    fn markdown_of(&self, text: &str, info: &str, what: &str) -> String {
        let Some(kept) = self.kept(text) else {
            let lines = lines_said(lines_of(text).len());
            return format!("*({what} left out, {lines})*\n\n");
        };
        if text.is_empty() {
            return format!("*(empty {what})*\n\n");
        }
        let more = match kept.more {
            0 => String::new(),
            n => format!("*… {}*\n", more_lines(n)),
        };
        fenced(&kept.text, info) + &more + "\n"
    }

    fn markdown_parts(&self, parts: &[Given]) -> String {
        if self.tools == Tools::Out {
            return format!("*(output left out, {})*\n\n", counted(parts));
        }
        if parts.is_empty() {
            return "*(empty)*\n\n".to_string();
        }
        let part = |part: &Given| match part {
            Given::Text(text) => self.markdown_of(text, "text", "output"),
            Given::Note(note) => format!("*{note}*\n\n"),
            Given::Json(json) => self.markdown_of(&pretty(json), "json", "output"),
        };
        parts.iter().map(part).collect()
    }

    /// `word`, and how long the thinking took.
    fn thinking(&self, word: &str) -> String {
        let mut said = word.to_string();
        let ms = self.beside.thought_ms.as_ref();
        push(&mut said, ms, |ms| format!(" · {}", took(*ms)));
        said
    }
}

/// Adds what `say` makes of `held`, when it is there.
fn push<T: ?Sized>(said: &mut String, held: Option<&T>, say: impl Fn(&T) -> String) {
    said.extend(held.map(say));
}

/// How a call ended, where its line says it.
fn ended(is_error: bool) -> &'static str {
    if is_error {
        "error"
    } else {
        "no error"
    }
}

/// What is said of what a file held.
fn content(is_text: bool) -> &'static str {
    if is_text {
        "content"
    } else {
        "content, bytes in base64"
    }
}

fn in_code(json: &Json) -> String {
    format!(" · {}", code(&json.to_string()))
}

/// `3 more lines`.
fn more_lines(n: usize) -> String {
    let said = lines_said(n);
    said.replacen(' ', " more ", 1)
}

fn fenced(text: &str, info: &str) -> String {
    let fence = fence(text);
    let end = if text.ends_with('\n') { "" } else { "\n" };
    format!("{fence}{info}\n{text}{end}{fence}\n")
}

/// How many lines the parts have together.
fn counted(parts: &[Given]) -> String {
    let lines = |part: &Given| match part {
        Given::Text(text) | Given::Note(text) => lines_of(text).len(),
        Given::Json(json) => lines_of(&pretty(json)).len(),
    };
    lines_said(parts.iter().map(lines).sum())
}

#[cfg(test)]
#[path = "../tests/export/forms.rs"]
mod tests;
