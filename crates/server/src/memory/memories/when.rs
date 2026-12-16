//! Memory times as people say them: the hour a memory shows, and the span a message names,
//! such as "yesterday", "on Tuesday at 3" or "ayer por la tarde".

use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveTime, TimeZone, Utc, Weekday};
use chrono_tz::Tz;

/// `YYYY-MM-DD HH:00` of `at` in `zone`, as the models read memory times.
pub(crate) fn local_hour(at: DateTime<Utc>, zone: Tz) -> String {
    at.with_timezone(&zone).format("%Y-%m-%d %H:00").to_string()
}

/// The UTC instant of `hour` o'clock on `day` in `zone`; the first one when clocks repeat it,
/// the hour after when they skip it.
pub(crate) fn local_instant(day: NaiveDate, hour: u32, zone: Tz) -> Option<DateTime<Utc>> {
    let time = NaiveTime::from_hms_opt(hour.min(23), 0, 0)?;
    let local = day.and_time(time);
    zone.from_local_datetime(&local)
        .earliest()
        .or_else(|| {
            zone.from_local_datetime(&(local + Duration::hours(1)))
                .earliest()
        })
        .map(|at| at.with_timezone(&Utc))
}

/// A part of the day, as hours `from..to`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Hours {
    from: u32,
    to: u32,
}

const WHOLE_DAY: Hours = Hours { from: 0, to: 24 };
const MORNING: Hours = Hours { from: 5, to: 12 };
const AFTERNOON: Hours = Hours { from: 12, to: 18 };
const EVENING: Hours = Hours { from: 18, to: 24 };

/// The days a message names, oldest first, and the hours on them.
#[derive(Debug)]
struct Named {
    first: NaiveDate,
    days: i64,
    hours: Hours,
}

/// The span of time `text` names, in UTC, when it names a day; `now` and `zone` place "yesterday".
/// An hour named with the day narrows it to that hour, give or take one.
pub(crate) fn mentioned_span(
    text: &str,
    now: DateTime<Utc>,
    zone: Tz,
) -> Option<(DateTime<Utc>, DateTime<Utc>)> {
    let today = now.with_timezone(&zone).date_naive();
    let lower = text.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !(c.is_alphanumeric() || c == ':' || c == '-'))
        .filter(|word| !word.is_empty())
        .collect();
    let mut named = named_days(&words, today)?;

    if let Some(part) = part_of_day(&words) {
        named.hours = part;
    }

    if let Some(hour) = named_hour(&words) {
        named.hours = Hours {
            from: hour.saturating_sub(1),
            to: (hour + 2).min(24),
        };
    }

    let last = named.first + Duration::days(named.days - 1);
    let from = local_instant(named.first, named.hours.from, zone)?;
    let to = if named.hours.to == 24 {
        local_instant(last + Duration::days(1), 0, zone)?
    } else {
        local_instant(last, named.hours.to, zone)?
    };
    Some((from, to))
}

fn named_days(words: &[&str], today: NaiveDate) -> Option<Named> {
    let day = |first: NaiveDate| Named {
        first,
        days: 1,
        hours: WHOLE_DAY,
    };
    let pair = |a: &str, b: &str| words.windows(2).any(|w| w[0] == a && w[1] == b);

    if pair("last", "night") || words.contains(&"anoche") {
        return Some(Named {
            first: today - Duration::days(1),
            days: 1,
            hours: EVENING,
        });
    }

    if pair("last", "week") || pair("semana", "pasada") {
        let monday = today - Duration::days(i64::from(today.weekday().num_days_from_monday()));
        return Some(Named {
            first: monday - Duration::days(7),
            days: 7,
            hours: WHOLE_DAY,
        });
    }

    if pair("this", "week") || pair("esta", "semana") {
        let monday = today - Duration::days(i64::from(today.weekday().num_days_from_monday()));
        return Some(Named {
            first: monday,
            days: i64::from(today.weekday().num_days_from_monday()) + 1,
            hours: WHOLE_DAY,
        });
    }

    for (i, word) in words.iter().enumerate() {
        match *word {
            "yesterday" | "ayer" => return Some(day(today - Duration::days(1))),
            "today" | "hoy" => return Some(day(today)),
            "tonight" => {
                return Some(Named {
                    first: today,
                    days: 1,
                    hours: EVENING,
                });
            }
            "ago" if i >= 2 && matches!(words[i - 1], "day" | "days") => {
                if let Ok(count) = words[i - 2].parse::<i64>() {
                    return Some(day(today - Duration::days(count)));
                }
            }
            _ => {}
        }

        if let Ok(date) = NaiveDate::parse_from_str(word, "%Y-%m-%d") {
            return Some(day(date));
        }

        if let Some(weekday) = weekday(word) {
            // The latest such day up to today: "on Tuesday" asks about the past.
            let back =
                (7 + today.weekday().num_days_from_monday() - weekday.num_days_from_monday()) % 7;
            let last = words.get(i.wrapping_sub(1)) == Some(&"last") && back == 0;
            let back = if last { 7 } else { back };
            return Some(day(today - Duration::days(i64::from(back))));
        }
    }

    None
}

fn weekday(word: &str) -> Option<Weekday> {
    Some(match word {
        "monday" | "lunes" => Weekday::Mon,
        "tuesday" | "martes" => Weekday::Tue,
        "wednesday" | "miércoles" | "miercoles" => Weekday::Wed,
        "thursday" | "jueves" => Weekday::Thu,
        "friday" | "viernes" => Weekday::Fri,
        "saturday" | "sábado" | "sabado" => Weekday::Sat,
        "sunday" | "domingo" => Weekday::Sun,
        _ => return None,
    })
}

fn part_of_day(words: &[&str]) -> Option<Hours> {
    words.iter().find_map(|word| match *word {
        "morning" | "mañana" => Some(MORNING),
        "afternoon" | "tarde" => Some(AFTERNOON),
        "evening" | "noche" => Some(EVENING),
        _ => None,
    })
}

/// The hour after "at" or "a las", or any "3pm" or "15:00"; 1 to 7 without am read as afternoon.
fn named_hour(words: &[&str]) -> Option<u32> {
    for (i, word) in words.iter().enumerate() {
        let after_at = i > 0 && matches!(words[i - 1], "at" | "las" | "around");
        let (number, suffix) = split_suffix(word);
        let suffix = match suffix {
            "" => words
                .get(i + 1)
                .copied()
                .filter(|next| matches!(*next, "am" | "pm"))
                .unwrap_or(""),
            other => other,
        };
        let (hour, minutes) = match number.split_once(':') {
            Some((hour, minutes)) => (hour, Some(minutes)),
            None => (number, None),
        };
        let Ok(hour) = hour.parse::<u32>() else {
            continue;
        };

        if minutes.is_some_and(|minutes| minutes.parse::<u32>().is_err()) {
            continue;
        }

        if !(after_at || !suffix.is_empty() || minutes.is_some()) || hour > 23 {
            continue;
        }

        let hour = match suffix {
            "pm" if hour < 12 => hour + 12,
            "am" if hour == 12 => 0,
            "" if (1..=7).contains(&hour) && minutes.is_none() => hour + 12,
            _ => hour,
        };
        return Some(hour);
    }

    None
}

fn split_suffix(word: &str) -> (&str, &str) {
    for suffix in ["am", "pm", "h"] {
        if let Some(number) = word.strip_suffix(suffix)
            && !number.is_empty()
        {
            return (number, if suffix == "h" { "" } else { suffix });
        }
    }

    (word, "")
}

#[cfg(test)]
#[path = "../../tests/memory_memories_when.rs"]
mod tests;
