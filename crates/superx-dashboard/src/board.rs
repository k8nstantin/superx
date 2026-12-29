//! The spans and counts of the pages as the operator approved them. They are
//! the drawing's, not a policy: what may be tuned is a parameter.

use chrono::{DateTime, TimeDelta, Utc};

use crate::time::{last_days, Zone};

/// The last 24 hours.
pub const LAST_DAY: TimeDelta = TimeDelta::hours(24);
/// The hours on the face of its clock.
pub const HOURS: u32 = 24; // skill-allow: §9-const — a day has 24
/// The last 7 days.
pub const WEEK: TimeDelta = TimeDelta::days(7);
/// The time the replies on a card of a session are of.
pub const CARD_SPAN: TimeDelta = TimeDelta::hours(2);
/// One bar on such a card.
pub const CARD_BAR: TimeDelta = TimeDelta::minutes(5);
/// The part of an hour an agent's time is counted by.
pub const SLOT: TimeDelta = TimeDelta::minutes(10);
/// One bar of the clock of the last 24 hours.
pub const CLOCK_SLOT: TimeDelta = TimeDelta::minutes(15);
/// The least of the operator's time a day's ratio is made of.
pub const LEAST_OF_YOURS: TimeDelta = TimeDelta::minutes(15);
/// The days of a page's longest span, today among them.
pub const DAYS: u64 = 30; // skill-allow: §9-const — fixed by the approved boards
/// The least turns a day's measure for each turn is made of.
pub const LEAST_TURNS: u64 = 10; // skill-allow: §9-const — fixed by the approved boards
/// The least replies of a session that is named once it has ended.
pub const LEAST_REPLIES: usize = 5; // skill-allow: §9-const — fixed by the approved boards
/// The tasks shown before the button for the rest.
pub const TASKS: usize = 10; // skill-allow: §9-const — fixed by the approved boards
/// Products with a smaller part of the tokens of a flow stand together.
pub const SMALL_PART: f64 = 0.01; // skill-allow: §9-const — fixed by the approved boards
/// The sessions whose contexts are drawn.
pub const CONTEXTS: usize = 4; // skill-allow: §9-const — fixed by the approved boards

/// How many usual days a spoke of the picture You is long.
pub const USUAL_TIMES: f64 = 3.0; // skill-allow: §9-const — fixed by the approved boards
/// The powers of ten from which a scale is marked at each power alone.
pub const WIDE_SCALE: i32 = 3; // skill-allow: §9-const — fixed by the approved boards
/// The most steps of a scale that begins at none.
pub const SCALE_STEPS: f64 = 4.0; // skill-allow: §9-const — fixed by the approved boards
/// The marks between two powers of ten.
pub const SCALE_MARKS: [f64; 3] = [1.0, 2.0, 5.0];

/// The first moment of the longest span that ends at `now`.
#[must_use]
pub fn month(zone: Zone, now: DateTime<Utc>) -> DateTime<Utc> {
    let first = last_days(zone, now, DAYS).first().copied();
    zone.start_of(first.unwrap_or_else(|| zone.day(now)))
}
