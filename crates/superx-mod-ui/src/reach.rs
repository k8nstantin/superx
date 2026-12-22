//! Where in time a session's action events lie, so that its feed reads them
//! there and nowhere else.
//!
//! `telemetry_stream` is indexed by `valid_from` and by `(agent,
//! valid_from)`. An event belongs to a session by its subject, or by its
//! agent and its source key, and no index serves that "or": a read of the
//! newest ones walks the stream back until it has a page. For a session
//! with few events, or an old one, that is most of the stream: 9.7 s on
//! 580,000 events, against 0.05 s inside the session's own stretch
//! (2026-12-22). The sessions tally reads every event once, so it knows the
//! stretch.

use chrono::{DateTime, TimeDelta, Utc};

/// When a session's events were captured, as far as the tally has read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reach {
    /// The first and the last of its events the tally has read; `None` when
    /// it has read none.
    pub held: Option<(DateTime<Utc>, DateTime<Utc>)>,
    /// Every event captured before this has been read. A later one may not
    /// have been, and is always looked for.
    pub read_to: DateTime<Utc>,
}

/// One stretch of the stream to read: `from` and later, before `until`; open
/// on a side that names no instant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Window {
    pub from: Option<DateTime<Utc>>,
    pub until: Option<DateTime<Utc>>,
}

/// The stretches that hold every event of a session's page: captured at
/// `since` or later when it is given, and before `before` when it is. They
/// never overlap. With no `reach` it is the one stretch between the two.
pub(crate) fn windows(
    reach: Option<Reach>,
    since: Option<DateTime<Utc>>,
    before: Option<DateTime<Utc>>,
) -> Vec<Window> {
    let since = since.map(second_before);
    let Some(reach) = reach else { return vec![Window { from: since, until: before }] };
    let tail = second_before(reach.read_to);
    let mut known = Vec::new();
    match reach.held.map(|(first, last)| (second_before(first), second_after(last))) {
        Some((first, end)) if end >= tail => known.push((first, None)),
        Some((first, end)) => known.extend([(first, Some(end)), (tail, None)]),
        None => known.push((tail, None)),
    }
    known
        .into_iter()
        .map(|(from, until)| Window {
            from: Some(since.map_or(from, |since| since.max(from))),
            until: match (until, before) {
                (Some(until), Some(before)) => Some(until.min(before)),
                (until, before) => until.or(before),
            },
        })
        .filter(|w| w.from.zip(w.until).is_none_or(|(from, until)| from < until))
        .collect()
}

/// A bound every row captured at `at` or later lies past: inside the second
/// before `at`'s. The engine's index keeps whole seconds in order but not
/// the rows within one (#487), so a bound never lies in a second it means
/// to read.
fn second_before(at: DateTime<Utc>) -> DateTime<Utc> {
    second_after(at - TimeDelta::seconds(2))
}

/// The bound a backward page reads to: just past the cursor's second, so
/// the page holds that second whole (#487).
pub(crate) fn second_after(cut: DateTime<Utc>) -> DateTime<Utc> {
    DateTime::from_timestamp(cut.timestamp() + 1, 1_000).unwrap_or(cut)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(secs: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(1_800_000_000 + secs, 500_000_000).expect("a time")
    }

    fn holds(windows: &[Window], t: DateTime<Utc>) -> usize {
        windows.iter().filter(|w| w.from.is_none_or(|f| t >= f) && w.until.is_none_or(|u| t < u)).count()
    }

    /// Whatever is asked, a row that may belong to the page lies in one
    /// window and never in two; what lies well outside is not read.
    #[test]
    fn every_row_a_page_may_hold_lies_in_exactly_one_window() {
        let reaches = [
            None,
            Some(Reach { held: None, read_to: at(1000) }),
            Some(Reach { held: Some((at(100), at(200))), read_to: at(1000) }),
            Some(Reach { held: Some((at(100), at(1005))), read_to: at(1000) }),
            Some(Reach { held: Some((at(100), at(999))), read_to: at(1000) }),
        ];
        for reach in reaches {
            for since in [None, Some(at(150)), Some(at(998)), Some(at(1100))] {
                for before in [None, Some(at(120)), Some(at(180)), Some(at(1001)), Some(at(1200))] {
                    let windows = windows(reach, since, before.map(second_after));
                    for secs in 0..1300 {
                        let t = at(secs);
                        let asked = since.is_none_or(|s| t >= s) && before.is_none_or(|b| t <= b);
                        let may_hold = reach.is_none_or(|r| {
                            t >= r.read_to || r.held.is_some_and(|(first, last)| t >= first && t <= last)
                        });
                        let n = holds(&windows, t);
                        assert!(n <= 1, "{reach:?} {since:?} {before:?}: {t} is read {n} times");
                        assert!(n == 1 || !(asked && may_hold), "{reach:?} {since:?} {before:?}: {t} is not read");
                    }
                }
            }
        }
    }

    /// An old session's page reads its own stretch and what the tally has
    /// not read yet, not the stream between them.
    #[test]
    fn the_stream_between_a_session_and_the_present_is_not_read() {
        let reach = Reach { held: Some((at(100), at(200))), read_to: at(100_000) };
        let windows = windows(Some(reach), None, None);
        assert_eq!(windows.len(), 2);
        assert_eq!(holds(&windows, at(50_000)), 0);
        assert_eq!(holds(&windows, at(50)), 0);
        assert_eq!(holds(&windows, at(100_001)), 1);
    }
}
