//! How many reports each key may send in a UTC day.

use std::collections::HashMap;
use std::sync::Mutex;

use chrono::NaiveDate;
use iroh::EndpointId;

/// Keys counted in a day. Keys cost nothing to make, so past this a key not
/// yet counted is refused for the rest of the day.
const MAX_KEYS: usize = 10_000;

pub(crate) struct KeyLimit {
    per_day: u32,
    counts: Mutex<Counts>,
}

struct Counts {
    today: NaiveDate,
    keys: HashMap<EndpointId, Count>,
}

struct Count {
    day: NaiveDate,
    sent: u32,
}

impl KeyLimit {
    pub(crate) fn new(per_day: u32) -> Self {
        Self {
            per_day,
            counts: Mutex::new(Counts {
                today: NaiveDate::MIN,
                keys: HashMap::new(),
            }),
        }
    }

    /// Uses one of `key`'s reports for `day`; false when none are left.
    pub(crate) fn take(&self, key: EndpointId, day: NaiveDate) -> bool {
        let mut counts = crate::lock(&self.counts);
        let Counts { today, keys } = &mut *counts;

        if day > *today {
            *today = day;
            keys.retain(|_, count| count.day >= day);
        }

        if keys.len() >= MAX_KEYS && !keys.contains_key(&key) {
            return false;
        }

        let count = keys.entry(key).or_insert(Count { day, sent: 0 });

        if count.day != day {
            *count = Count { day, sent: 0 };
        }

        let allowed = count.sent < self.per_day;

        if allowed {
            count.sent += 1;
        }

        allowed
    }

    /// Returns the report `take` used for `day`, for one the store then failed to keep.
    pub(crate) fn give_back(&self, key: EndpointId, day: NaiveDate) {
        if let Some(count) = crate::lock(&self.counts)
            .keys
            .get_mut(&key)
            .filter(|count| count.day == day)
        {
            count.sent = count.sent.saturating_sub(1);
        }
    }
}
