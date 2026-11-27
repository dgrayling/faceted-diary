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
