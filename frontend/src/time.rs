//! Date helpers. Timestamps arrive as UTC RFC3339; these render them in local time.
use js_sys::Date;
use wasm_bindgen::JsValue;

const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const MONTHS_LONG: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September",
    "October", "November", "December",
];

fn parse(iso: &str) -> Date {
    Date::new(&JsValue::from_str(iso))
}

pub fn millis(iso: &str) -> f64 {
    parse(iso).get_time()
}

/// "Thu 27 Nov 2026, 18:04"
pub fn full(iso: &str) -> String {
    let d = parse(iso);
    format!(
        "{} {} {} {}, {:02}:{:02}",
        DAYS[d.get_day() as usize],
        d.get_date(),
        MONTHS[d.get_month() as usize],
        d.get_full_year(),
        d.get_hours(),
        d.get_minutes()
    )
}

/// "Thu 27, 18:04" (for use under a month heading)
pub fn day_time(iso: &str) -> String {
    let d = parse(iso);
    format!(
        "{} {}, {:02}:{:02}",
        DAYS[d.get_day() as usize],
        d.get_date(),
        d.get_hours(),
        d.get_minutes()
    )
}

/// "November 2026"
pub fn month_heading(iso: &str) -> String {
    let d = parse(iso);
    format!("{} {}", MONTHS_LONG[d.get_month() as usize], d.get_full_year())
}

/// Short relative age: "today", "yesterday", "5 days ago", "3 months ago".
pub fn ago(iso: &str) -> String {
    let days = ((Date::now() - millis(iso)) / 86_400_000.0).floor() as i64;
    match days {
        i64::MIN..=0 => "today".into(),
        1 => "yesterday".into(),
        2..=59 => format!("{days} days ago"),
        60..=729 => format!("{} months ago", days / 30),
        _ => format!("{} years ago", days / 365),
    }
}

/// Human gap between two timestamps: "same day", "3 days later", "2 months later".
pub fn gap(earlier: &str, later: &str) -> String {
    let days = ((millis(later) - millis(earlier)) / 86_400_000.0).floor() as i64;
    match days {
        i64::MIN..=0 => "same day".into(),
        1 => "1 day later".into(),
        2..=59 => format!("{days} days later"),
        60..=729 => format!("{} months later", days / 30),
        _ => format!("{} years later", days / 365),
    }
}

/// "5 Dec" (or "5 Dec 2025" when not in the current year), in local time.
pub fn short_date(iso: &str) -> String {
    let d = parse(iso);
    let this_year = Date::new_0().get_full_year();
    if d.get_full_year() == this_year {
        format!("{} {}", d.get_date(), MONTHS[d.get_month() as usize])
    } else {
        format!("{} {} {}", d.get_date(), MONTHS[d.get_month() as usize], d.get_full_year())
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum DueState {
    Overdue,
    Soon,
    Later,
}

/// Local midnight of a "YYYY-MM-DD" date.
fn local_day(ymd: &str) -> Option<Date> {
    let mut it = ymd.splitn(3, '-').map(|p| p.parse::<u32>().ok());
    let (y, m, d) = (it.next()??, it.next()??, it.next()??);
    Some(Date::new_with_year_month_day(y, m as i32 - 1, d as i32))
}

/// Whole days from today (local) until a "YYYY-MM-DD" date; negative if past.
pub fn days_until(ymd: &str) -> Option<i64> {
    let due = local_day(ymd)?;
    let now = Date::new_0();
    let today = Date::new_with_year_month_day(now.get_full_year(), now.get_month() as i32, now.get_date() as i32);
    // round, not floor: a DST change makes some days 23 or 25 hours long
    Some(((due.get_time() - today.get_time()) / 86_400_000.0).round() as i64)
}

/// Deadline badge text and urgency: "Overdue 3 days", "Due today", "Due tomorrow", "Due Fri 5 Dec".
pub fn due_label(ymd: &str) -> (String, DueState) {
    let Some(days) = days_until(ymd) else { return (format!("Due {ymd}"), DueState::Later) };
    let d = local_day(ymd).expect("parsed above");
    let date = format!("{} {} {}", DAYS[d.get_day() as usize], d.get_date(), MONTHS[d.get_month() as usize]);
    match days {
        i64::MIN..=-2 => (format!("Overdue {} days · {date}", -days), DueState::Overdue),
        -1 => (format!("Overdue 1 day · {date}"), DueState::Overdue),
        0 => ("Due today".into(), DueState::Soon),
        1 => ("Due tomorrow".into(), DueState::Soon),
        2 => (format!("Due {date}"), DueState::Soon),
        _ => (format!("Due {date}"), DueState::Later),
    }
}
