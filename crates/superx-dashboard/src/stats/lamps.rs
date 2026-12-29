//! The section Warnings: a lamp for each thing that can need a look, and the
//! six numbers under them.

use chrono::TimeDelta;
use serde::Serialize;
use ts_rs::TS;

use crate::say::{count, many, percent, time, Amount};
use crate::states::State;
use crate::sums::Both;
use crate::today::boxes::Box as Lit;
use crate::today::{Page, Tone};
use crate::work::Work;

use super::totals::Totals;
use super::{deviations::Deviations, exposure::Exposure, systems::Systems, Num};

/// A section of the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub enum Section {
    /// Running now.
    #[serde(rename = "Running now")]
    Now,
    /// Tokens.
    Tokens,
    /// Quality.
    Quality,
    /// Deviations.
    Deviations,
    /// Fleet.
    Fleet,
    /// Systems.
    Systems,
}

/// One lamp.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Lamp {
    /// Its name.
    pub name: String,
    /// What it says.
    pub word: String,
    /// More of it, for the pointer.
    pub hover: String,
    /// Its colour.
    pub tone: Tone,
    /// The section that says more.
    pub opens: Section,
}

/// One of the six numbers.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Number {
    /// Its name.
    pub name: String,
    /// The number, as it is shown when it is no number of tokens.
    pub word: String,
    /// The number of tokens it is.
    pub tokens: Option<Amount>,
    /// The line under it.
    pub line: String,
    /// Of how many hours how many had a message, drawn as a strip.
    pub strip: Option<(Num, Num)>,
}

/// The sections the lamps look at.
#[derive(Clone, Copy)]
pub struct Sections<'s> {
    /// What the range comes to.
    pub totals: &'s Totals,
    /// What went another way.
    pub deviations: &'s Deviations,
    /// What was sent.
    pub exposure: &'s Exposure,
    /// The programs.
    pub systems: &'s Systems,
}

/// Every lamp, in the order the page draws them.
#[must_use]
pub fn lamps(page: &Page<'_, '_>, lit: &[Lit], of: Sections<'_>) -> Vec<Lamp> {
    use Section::{Deviations, Fleet, Now, Quality, Systems, Tokens};
    let old = |name: &str, opens| {
        let found = lit.iter().find(|lit| lit.name == name);
        found.map(|lit| from_a_box(lit, opens))
    };
    let totals = of.totals;
    let counted = |name: &str, n: Num, tone, opens| Some(counted(name, n, tone, opens));
    let lamps = [
        Some(last_captured(page)),
        old("Capture", Systems).map(|lamp| renamed(lamp, "Capture complete")),
        old("Waiting for you", Now),
        Some(programs(of.systems)),
        counted("Circling", of.deviations.circling, Tone::Look, Now),
        old("Context", Now),
        counted("Tests failed", totals.all.failed_tests, Tone::Bad, Quality),
        counted("Compile errors", totals.compile_errors, Tone::Look, Quality),
        Some(tool_failures(page, totals)),
        counted("Interventions", totals.stepped_in, Tone::Look, Deviations),
        counted("Denials", totals.denials, Tone::Look, Deviations),
        counted("Compactions", totals.emptied, Tone::Look, Quality),
        counted("Interrupted", totals.interrupted, Tone::Look, Quality),
        counted("Secrets sent", of.exposure.secrets, Tone::Bad, Tokens),
        counted("Outside reads", of.exposure.outside, Tone::Look, Tokens).map(|lamp| Lamp {
            hover: of.exposure.outside_files.join("\n"),
            ..lamp
        }),
        Some(sample(page)),
        old("Tokens spent, nothing left", Fleet),
        old("Unchecked work", Fleet),
        old("Agents on the same branch", Now),
        old("Adapters", Systems),
    ];
    lamps.into_iter().flatten().collect()
}

fn from_a_box(lit: &Lit, opens: Section) -> Lamp {
    Lamp {
        name: lit.name.clone(),
        word: lit.word.clone(),
        hover: lit.line.clone(),
        tone: lit.tone,
        opens,
    }
}

fn renamed(lamp: Lamp, name: &str) -> Lamp {
    Lamp {
        name: name.to_string(),
        ..lamp
    }
}

/// A lamp that is right at nothing, and `tone` at one or more.
fn counted(name: &str, n: Num, tone: Tone, opens: Section) -> Lamp {
    Lamp {
        name: name.to_string(),
        word: count(n.0),
        hover: String::new(),
        tone: if n.0 == 0 { Tone::Good } else { tone },
        opens,
    }
}

/// How long ago the last line was captured: old only while a session runs.
fn last_captured(page: &Page<'_, '_>) -> Lamp {
    let work = page.work;
    let last = work.sessions.iter().map(|seen| seen.last.at).max();
    let runs = work
        .sessions
        .iter()
        .any(|seen| seen.state == State::Running);
    let ago = last.and_then(|last| (work.now - last).to_std().ok());
    let secs = ago.map_or(0, |ago| ago.as_secs());
    let bands = work.params.bands;
    let tone = match last {
        None => Tone::NotKnown,
        Some(_) if runs && secs >= bands.lag_bad => Tone::Bad,
        Some(_) if runs && secs >= bands.lag_warn => Tone::Look,
        Some(_) => Tone::Good,
    };
    let word = last.map_or_else(
        || "nothing yet".to_string(),
        |last| format!("{} ago", time((work.now - last).max(TimeDelta::zero()))),
    );
    Lamp {
        name: "Last captured".to_string(),
        word,
        hover: String::new(),
        tone,
        opens: Section::Systems,
    }
}

fn programs(systems: &Systems) -> Lamp {
    let names = |runs: Option<bool>| -> Vec<&str> {
        let such = systems
            .programs
            .iter()
            .filter(|program| program.runs == runs);
        such.map(|program| program.name.as_str()).collect()
    };
    let (down, not_known) = (names(Some(false)), names(None));
    let (tone, word, hover) = match (down.as_slice(), not_known.as_slice()) {
        ([], []) => (Tone::Good, "all up".to_string(), String::new()),
        ([], unsure) => (Tone::NotKnown, "not known".to_string(), unsure.join(", ")),
        (down, _) => {
            let n = many(crate::len64(down.len()), "is down", "are down");
            (Tone::Bad, n, down.join(", "))
        }
    };
    Lamp {
        name: "Programs".to_string(),
        word,
        hover,
        tone,
        opens: Section::Systems,
    }
}

fn tool_failures(page: &Page<'_, '_>, totals: &Totals) -> Lamp {
    let bands = page.work.params.bands;
    let share = totals.fail_share.unwrap_or(0.0);
    let tone = match share * 100.0 {
        failed if failed >= bands.tool_fail_bad => Tone::Bad,
        failed if failed >= bands.tool_fail_warn => Tone::Look,
        _ => Tone::Good,
    };
    Lamp {
        name: "Tool failures".to_string(),
        word: percent(share),
        hover: format!(
            "{} of {} calls failed",
            count(totals.all.fails.0),
            count(totals.ended.0)
        ),
        tone,
        opens: Section::Quality,
    }
}

/// Whether the numbers are of every line there is.
fn sample(page: &Page<'_, '_>) -> Lamp {
    let left = page.going.left;
    let (tone, word) = if left > 0 {
        (Tone::Look, format!("{} left out", count(left)))
    } else {
        (Tone::Good, "complete".to_string())
    };
    Lamp {
        name: "Sample".to_string(),
        word,
        hover: "Whether every captured line of the range is counted".to_string(),
        tone,
        opens: Section::Systems,
    }
}

/// The tokens and the messages of the last hour.
fn last_hour(work: &Work<'_>) -> (Both, u64) {
    let from = work.now - TimeDelta::hours(1);
    let mut written = Both::default();
    let mut messages = 0;
    for worked in work.since(from) {
        written.add(worked.reply.piece.tokens.written, worked.scale);
        messages += 1;
    }
    let others = work.sessions.iter();
    let others = others.flat_map(|seen| seen.facts.messages.range(from..));
    (written, messages + others.map(|(_, n)| n).sum::<u64>())
}

fn number(name: &str, word: String, line: &str) -> Number {
    Number {
        name: name.to_string(),
        word,
        tokens: None,
        line: line.to_string(),
        strip: None,
    }
}

/// The six numbers, in the order the page draws them.
#[must_use]
pub fn numbers(page: &Page<'_, '_>, lit: &[Lit], totals: &Totals) -> Vec<Number> {
    let work = page.work;
    let (written, messages) = last_hour(work);
    let running = work
        .sessions
        .iter()
        .filter(|seen| seen.state == State::Running);
    let running = format!("{} running", count(crate::len64(running.count())));
    let sessions = count(crate::len64(work.sessions.len()));
    let sessions = format!("{sessions} sessions in {} days", work.days().max(1));
    let capture = lit.iter().find(|lit| lit.name == "Capture");
    let (Num(active), Num(hours)) = (totals.active_hours, totals.hours);
    vec![
        number("In the air", running, &sessions),
        number(
            "Agents at once",
            count(totals.at_once.0),
            "most at the same time",
        ),
        Number {
            tokens: Some(work.amount(written)),
            ..number("Written, last hour", String::new(), "tokens")
        },
        number(
            "Throughput",
            format!("{}/h", count(messages)),
            "messages, last hour",
        ),
        number(
            "Last captured",
            last_captured(page).word,
            capture.map_or("", |lit| lit.word.as_str()),
        ),
        Number {
            strip: Some((Num(active), Num(hours))),
            ..number("Clock coverage", format!("{active}/{hours}"), "")
        },
    ]
}
