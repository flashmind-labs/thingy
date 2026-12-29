//! Memory times as people say them: the hour a memory shows, and the span a message names,
//! such as "yesterday", "on Tuesday at 3", "ayer por la tarde" or "hier soir", in the languages
//! the word lists below hold. A message in another language gets recall by meaning alone, and
//! the `memory` tool's `from` and `to`, which the model writes as dates in any language.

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

/// The furthest back "days ago" counts, a century; a count past it names no day.
const MAX_DAYS_AGO: i64 = 36_500;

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

/// Whether `text` asks about what happened, with a recall verb or a past tense such as "what did
/// we do today" or "¿qué hicimos ayer?"; "summarize my messages from today" does not.
pub(crate) fn asks_about_past(text: &str) -> bool {
    let lower = text.to_lowercase();
    lower
        .split(|c: char| !(c.is_alphanumeric() || c == '-'))
        .any(|word| PAST.contains(&word))
}

/// Recall verbs and common past tenses, in the languages of the lists below.
const PAST: &[&str] = &[
    // English
    "did",
    "didn",
    "was",
    "were",
    "happened",
    "remember",
    "recall",
    "remind",
    "went",
    "told",
    "said",
    "talked",
    "discussed",
    "sent",
    "done",
    "earlier",
    "previously",
    // Spanish
    "hicimos",
    "hice",
    "hiciste",
    "hizo",
    "pasó",
    "paso",
    "recuerdas",
    "recuerda",
    "recuérdame",
    "dijiste",
    "dije",
    "fue",
    "fuimos",
    "hablamos",
    "enviaste",
    "envié",
    "mandaste",
    // Catalan
    "vam",
    "vaig",
    "vas",
    "recordes",
    "recorda",
    // French
    "fait",
    "était",
    "souviens",
    "rappelle",
    "rappelles",
    "dit",
    "envoyé",
    "parlé",
    // German
    "haben",
    "habe",
    "hast",
    "hatten",
    "gemacht",
    "erinnerst",
    "erinnere",
    "gesagt",
    "gesendet",
    "passiert",
    "war",
    "waren",
    // Italian
    "abbiamo",
    "fatto",
    "ricordi",
    "ricordami",
    "detto",
    "successo",
    "inviato",
    // Portuguese
    "fizemos",
    "fiz",
    "fez",
    "lembra",
    "lembras",
    "disse",
    "aconteceu",
    "enviou",
    // Dutch
    "deden",
    "deed",
    "gedaan",
    "herinner",
    "gezegd",
    "gebeurd",
    "gestuurd",
];

// Each list holds the word in English, Spanish, Catalan, French, German, Italian, Portuguese and
// Dutch. Words split at apostrophes, so "aujourd'hui" is "aujourd" and "hui".
const YESTERDAY: &[&str] = &[
    "yesterday",
    "ayer",
    "ahir",
    "gestern",
    "ieri",
    "ontem",
    "gisteren",
];
const BEFORE_YESTERDAY: &[&str] = &[
    "anteayer",
    "antier",
    "avant-hier",
    "abans-d",
    "vorgestern",
    "anteontem",
    "eergisteren",
    "altroieri",
];
const TODAY: &[&str] = &[
    "today", "hoy", "avui", "aujourd", "heute", "oggi", "hoje", "vandaag",
];
const LAST_NIGHT: &[&str] = &["anoche", "gisteravond"];
const LAST_WEEK: &[(&str, &str)] = &[
    ("last", "week"),
    ("semana", "pasada"),
    ("setmana", "passada"),
    ("semaine", "dernière"),
    ("letzte", "woche"),
    ("vergangene", "woche"),
    ("settimana", "scorsa"),
    ("semana", "passada"),
    ("vorige", "week"),
    ("afgelopen", "week"),
];
const THIS_WEEK: &[(&str, &str)] = &[
    ("this", "week"),
    ("esta", "semana"),
    ("aquesta", "setmana"),
    ("cette", "semaine"),
    ("diese", "woche"),
    ("questa", "settimana"),
    ("deze", "week"),
];
/// "days" after a count, as in "3 days ago" or "hace 3 días".
const DAYS: &[&str] = &[
    "day", "days", "día", "días", "dia", "dias", "dies", "jour", "jours", "tag", "tagen", "tage",
    "giorno", "giorni", "dag", "dagen",
];
/// A word that makes a count of days lie in the past.
const AGO: &[&str] = &[
    "ago", "hace", "fa", "vor", "há", "ha", "faz", "geleden", "atrás", "enrere",
];
/// Before a weekday, or after it, that it is the one of last week.
const LAST_BEFORE: &[&str] = &["last", "letzten", "letzte", "vorige", "afgelopen"];
const LAST_AFTER: &[&str] = &[
    "pasado", "passat", "passado", "dernier", "scorso", "passata",
];
const WEEKDAYS: &[(Weekday, &[&str])] = &[
    (
        Weekday::Mon,
        &[
            "monday",
            "lunes",
            "dilluns",
            "lundi",
            "montag",
            "lunedì",
            "lunedi",
            "segunda-feira",
            "maandag",
        ],
    ),
    (
        Weekday::Tue,
        &[
            "tuesday",
            "martes",
            "dimarts",
            "mardi",
            "dienstag",
            "martedì",
            "martedi",
            "terça-feira",
            "terça",
            "terca",
            "dinsdag",
        ],
    ),
    (
        Weekday::Wed,
        &[
            "wednesday",
            "miércoles",
            "miercoles",
            "dimecres",
            "mercredi",
            "mittwoch",
            "mercoledì",
            "mercoledi",
            "quarta-feira",
            "woensdag",
        ],
    ),
    (
        Weekday::Thu,
        &[
            "thursday",
            "jueves",
            "dijous",
            "jeudi",
            "donnerstag",
            "giovedì",
            "giovedi",
            "quinta-feira",
            "donderdag",
        ],
    ),
    (
        Weekday::Fri,
        &[
            "friday",
            "viernes",
            "divendres",
            "vendredi",
            "freitag",
            "venerdì",
            "venerdi",
            "sexta-feira",
            "sexta",
            "vrijdag",
        ],
    ),
    (
        Weekday::Sat,
        &[
            "saturday", "sábado", "sabado", "dissabte", "samedi", "samstag", "sabato", "zaterdag",
        ],
    ),
    (
        Weekday::Sun,
        &[
            "sunday", "domingo", "diumenge", "dimanche", "sonntag", "domenica", "zondag",
        ],
    ),
];
const PARTS: &[(Hours, &[&str])] = &[
    (
        MORNING,
        &[
            "morning",
            "mañana",
            "matí",
            "matin",
            "matinée",
            "vormittag",
            "morgens",
            "mattina",
            "mattino",
            "manhã",
            "ochtend",
        ],
    ),
    (
        AFTERNOON,
        &[
            "afternoon",
            "tarde",
            "tarda",
            "après-midi",
            "nachmittag",
            "pomeriggio",
            "middag",
        ],
    ),
    (
        EVENING,
        &[
            "evening", "night", "tonight", "noche", "vespre", "nit", "soir", "soirée", "nuit",
            "abend", "abends", "nacht", "sera", "notte", "noite", "avond",
        ],
    ),
];
/// Words before an hour, as in "at 3" or "a las 3".
const AT: &[&str] = &[
    "at", "around", "las", "les", "à", "vers", "um", "gegen", "alle", "verso", "às", "om", "rond",
];
/// German words that make "hier" mean "here" rather than French "yesterday".
const GERMAN: &[&str] = &[
    "ich", "bin", "ist", "sind", "du", "wir", "nicht", "und", "der", "die", "das",
];

fn named_days(words: &[&str], today: NaiveDate) -> Option<Named> {
    let day = |first: NaiveDate| Named {
        first,
        days: 1,
        hours: WHOLE_DAY,
    };
    let pair = |a: &str, b: &str| words.windows(2).any(|w| w[0] == a && w[1] == b);
    let has = |list: &[&str]| words.iter().any(|word| list.contains(word));
    let monday = today - Duration::days(i64::from(today.weekday().num_days_from_monday()));

    if pair("last", "night") || has(LAST_NIGHT) {
        return Some(Named {
            first: today - Duration::days(1),
            days: 1,
            hours: EVENING,
        });
    }

    if LAST_WEEK.iter().any(|(a, b)| pair(a, b)) {
        return Some(Named {
            first: monday - Duration::days(7),
            days: 7,
            hours: WHOLE_DAY,
        });
    }

    if THIS_WEEK.iter().any(|(a, b)| pair(a, b)) {
        return Some(Named {
            first: monday,
            days: i64::from(today.weekday().num_days_from_monday()) + 1,
            hours: WHOLE_DAY,
        });
    }

    let ago = has(AGO) || pair("y", "a");

    for (i, word) in words.iter().enumerate() {
        let before = words.get(i.wrapping_sub(1)).copied();
        let after = words.get(i + 1).copied();

        if BEFORE_YESTERDAY.contains(word)
            || (*word == "yesterday" && before == Some("before"))
            || (*word == "ieri" && before == Some("altro"))
        {
            return Some(day(today - Duration::days(2)));
        }

        if YESTERDAY.contains(word) || (*word == "hier" && !has(GERMAN)) {
            return Some(day(today - Duration::days(1)));
        }

        if TODAY.contains(word) {
            return Some(day(today));
        }

        if *word == "tonight" || (*word == "soir" && before == Some("ce")) {
            return Some(Named {
                first: today,
                days: 1,
                hours: EVENING,
            });
        }

        if ago
            && after.is_some_and(|after| DAYS.contains(&after))
            && let Ok(count) = word.parse::<i64>()
            && (0..=MAX_DAYS_AGO).contains(&count)
        {
            return Some(day(today - Duration::days(count)));
        }

        if let Ok(date) = NaiveDate::parse_from_str(word, "%Y-%m-%d") {
            return Some(day(date));
        }

        if let Some(weekday) = weekday(word) {
            // The latest such day up to today: "on Tuesday" asks about the past.
            let back =
                (7 + today.weekday().num_days_from_monday() - weekday.num_days_from_monday()) % 7;
            let last = before.is_some_and(|before| LAST_BEFORE.contains(&before))
                || after.is_some_and(|after| LAST_AFTER.contains(&after));
            let back = if last && back == 0 { 7 } else { back };
            return Some(day(today - Duration::days(i64::from(back))));
        }
    }

    None
}

fn weekday(word: &str) -> Option<Weekday> {
    WEEKDAYS
        .iter()
        .find(|(_, names)| names.contains(&word))
        .map(|(weekday, _)| *weekday)
}

fn part_of_day(words: &[&str]) -> Option<Hours> {
    words.iter().find_map(|word| {
        PARTS
            .iter()
            .find(|(_, names)| names.contains(word))
            .map(|(hours, _)| *hours)
    })
}

/// The hour after "at" or "a las", or any "3pm" or "15:00"; 1 to 7 without am read as afternoon.
fn named_hour(words: &[&str]) -> Option<u32> {
    for (i, word) in words.iter().enumerate() {
        let after_at = i > 0 && AT.contains(&words[i - 1]);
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
