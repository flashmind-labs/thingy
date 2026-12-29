import { dayDiff } from "../ui/format.ts";
import { dayMonth } from "./memory-sort-state.ts";

// When a routine runs: its schedule in words, and as the fields of a form.

/// How the form repeats a routine; place is a routine a place or an app
/// event starts, which the form leaves as it is.
export type Repeat = "day" | "weekdays" | "week" | "hour" | "once" | "cron" | "place";

/// The parts of the form that say when a routine runs.
export interface ScheduleFields {
  repeat: Repeat;
  /// Cron day numbers, Sunday 0.
  days: number[];
  /// `HH:MM`, and `YYYY-MM-DD` for a one-off.
  time: string;
  date: string;
  cron: string;
}

export const CRON_DAYS = [1, 2, 3, 4, 5, 6, 0];
export const DAY_NAMES = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
export const DAY_FULL = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

export const clock = (h: number, m: number) => `${h}:${String(m).padStart(2, "0")}`;
export const pad2 = (n: number | string) => String(n).padStart(2, "0");
export const dateValue = (d: Date) => `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())}`;

/// "today 9:00", "tomorrow 9:00", "Mon 9:00" or, further out, "12 Oct 9:00".
export function describeDay(at: Date) {
  const ahead = dayDiff(new Date(), at);
  const label = ahead === 0 ? "today" : ahead === 1 ? "tomorrow" : ahead > 1 && ahead < 7 ? DAY_NAMES[at.getDay()] : dayMonth(at);
  return `${label} ${clock(at.getHours(), at.getMinutes())}`;
}

/// The five fields of `s` when it is a cron at a set minute on any day of
/// any month, the only shapes the form writes; else null.
function cronParts(s: string) {
  const p = s.trim().split(/\s+/);
  return p.length !== 5 || p[2] !== "*" || p[3] !== "*" || !/^\d+$/.test(p[0]) ? null : p;
}

const PLACE_LIMIT: Record<string, string> = { daily: " · once a day at most", once: " · next time only" };

/// What starts a routine with an `event:<topic>` schedule.
const EVENT_WHEN: Record<string, string> = {
  mail: "On new mail",
  calendar_changes: "On a calendar change",
  calendar_upcoming: "Before a calendar event",
  github_reviews: "On a GitHub review request",
  github_mentions: "On a GitHub mention",
  github_assigned: "On a GitHub assignment",
  github_pull_requests: "On pull request activity",
  github_ci: "On a failed GitHub build",
  github_activity: "On GitHub comments",
  github_other: "On other GitHub activity",
  webhooks: "On a webhook",
  listeners: "On a listener event",
};

/// Reads the cron shapes the form writes as words, the same as the phone. Anything else shows as written.
export function routineWhen(s: string) {
  const place = /^(arrive|leave):[^:]+(?::(daily|once))?$/.exec(s);
  if (place) return (place[1] === "arrive" ? "When you arrive at a saved place" : "When you leave a saved place")
    + (PLACE_LIMIT[place[2]] ?? "");

  const topic = /^event:(.+)$/.exec(s);
  if (topic) return EVENT_WHEN[topic[1]] ?? "On an app event";

  if (/^\d{4}-\d\d-\d\dT/.test(s)) {
    const at = new Date(s);
    if (!isNaN(at.getTime())) return "Once, " + describeDay(at);
  }

  const every = /^(?:\*\/(\d+) \*|0 \*\/(\d+)) \* \* \*$/.exec(s.trim());
  // Only a step that divides the hour or the day comes round evenly.
  if (every?.[1] && Number(every[1]) > 1 && 60 % Number(every[1]) === 0) return `Every ${Number(every[1])} minutes`;
  if (every?.[2] && Number(every[2]) > 1 && 24 % Number(every[2]) === 0) return `Every ${Number(every[2])} hours`;

  const p = cronParts(s);
  if (!p) return s;
  const min = Number(p[0]), days = p[4];
  if (p[1] === "*" && days === "*") return min ? `Every hour at :${pad2(min)}` : "Every hour";
  if (!/^\d+$/.test(p[1])) return s;
  const at = clock(Number(p[1]), min);
  if (days === "*") return `Every day at ${at}`;
  if (days === "1-5") return `Weekdays at ${at}`;
  if (/^[0-6]$/.test(days)) return `Every ${DAY_FULL[Number(days)]} at ${at}`;
  if (/^[0-6](,[0-6])*$/.test(days)) return days.split(",").map(d => DAY_NAMES[Number(d)]).join(", ") + ` at ${at}`;
  return s;
}

/// The schedule the form describes, or "" when it is not complete.
export function scheduleOf(form: ScheduleFields) {
  if (form.repeat === "cron") return form.cron.trim();
  const [h, m] = form.time.split(":").map(Number);
  if (isNaN(h) || isNaN(m)) return "";
  if (form.repeat === "hour") return `${m} * * * *`;
  if (form.repeat === "day") return `${m} ${h} * * *`;
  if (form.repeat === "weekdays") return `${m} ${h} * * 1-5`;

  if (form.repeat === "week") {
    const days = CRON_DAYS.filter(d => form.days.includes(d));
    return days.length ? `${m} ${h} * * ${days.join(",")}` : "";
  }

  if (!form.date) return "";
  const at = new Date(`${form.date}T${form.time}`);
  return isNaN(at.getTime()) ? "" : at.toISOString();
}

/// The form fields for `schedule`, the shapes routineSchedule writes read
/// back. A place trigger stays as it is, anything else shows as cron.
export function routineFields(schedule: string): Partial<ScheduleFields> {
  if (/^(arrive|leave|event):/.test(schedule)) return { repeat: "place" };

  if (/^\d{4}-\d\d-\d\dT/.test(schedule)) {
    const at = new Date(schedule);
    if (!isNaN(at.getTime())) return { repeat: "once", date: dateValue(at), time: `${pad2(at.getHours())}:${pad2(at.getMinutes())}` };
  }

  const p = cronParts(schedule);
  const cron: Partial<ScheduleFields> = { repeat: "cron", cron: schedule };
  if (!p) return cron;
  if (p[1] === "*") return p[4] === "*" ? { repeat: "hour", time: `00:${pad2(p[0])}` } : cron;
  if (!/^\d+$/.test(p[1])) return cron;
  const time = `${pad2(p[1])}:${pad2(p[0])}`;
  if (p[4] === "*") return { repeat: "day", time };
  if (p[4] === "1-5") return { repeat: "weekdays", time };
  if (/^[0-6](,[0-6])*$/.test(p[4])) return { repeat: "week", time, days: p[4].split(",").map(Number) };
  return cron;
}
