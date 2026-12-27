// Words for numbers and times, as the command center window says them.

const ESCAPES: Record<string, string> = { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" };
/// `s` as HTML text or an attribute value.
export const esc = (s: unknown) => String(s ?? "").replace(/[&<>"']/g, c => ESCAPES[c]);

/// `s` as HTML text with its web addresses as links. Punctuation right after
/// an address belongs to the sentence.
export function linkified(s: string) {
  let html = "", last = 0;

  for (const m of s.matchAll(/https?:\/\/[^\s<>"']+/g)) {
    const url = m[0].replace(/[.,;:!?)\]]+$/, "");
    html += `${esc(s.slice(last, m.index))}<a href="${esc(url)}">${esc(url)}</a>`;
    last = m.index + url.length;
  }

  return html + esc(s.slice(last));
}

/// How each place says how long ago `ms` was:
/// - `short`: "now", "12 min", "3 h", "2 d"
/// - `since`: "just now", "12 min ago", "3 h ago", "2 d ago"
/// - `chat`: "now", "12 min ago", "3 h ago" the same day, "Yesterday", then the date
/// - `day`: "09:41" today, "Yesterday", "Thu" this week, then the date
///
/// A time of 0 or before is one nobody knows, such as a chat with no messages
/// left: it reads as nothing rather than a date in 1970.
export type AgoStyle = "short" | "since" | "chat" | "day";

export function formatAgo(ms: number, style: AgoStyle, now = Date.now()): string {
  if (ms <= 0) return "";

  const s = Math.max(0, Math.round((now - ms) / 1000));

  switch (style) {
    case "short":
      if (s < 60) return "now";
      if (s < 3600) return `${Math.round(s / 60)} min`;
      if (s < 86400) return `${Math.round(s / 3600)} h`;
      return `${Math.round(s / 86400)} d`;
    case "since": {
      const short = formatAgo(ms, "short", now);
      return short === "now" ? "just now" : `${short} ago`;
    }
    case "chat": {
      const at = new Date(ms), mins = Math.round((now - ms) / 60000);
      if (mins < 1) return "now";
      if (mins < 60) return `${mins} min ago`;
      const days = dayDiff(at, new Date(now));
      if (days === 0) return `${Math.round(mins / 60)} h ago`;
      if (days === 1) return "Yesterday";
      return at.toLocaleDateString(undefined, { day: "numeric", month: "short" });
    }
    case "day": {
      const at = new Date(ms), days = dayDiff(at, new Date(now));
      if (days <= 0) return at.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", hour12: false });
      if (days === 1) return "Yesterday";
      if (days < 7) return at.toLocaleDateString([], { weekday: "short" });
      return at.toLocaleDateString([], { day: "numeric", month: "short" });
    }
  }
}

/// How many days from `from` to `to`, by the calendar.
export function dayDiff(from: Date, to: Date) {
  const day = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  return Math.round((day(to) - day(from)) / 86400000);
}

/// "1 file", "3 files".
export function plural(n: number, one: string, many: string) { return `${n} ${n === 1 ? one : many}`; }

/// A refusal as the server said it, without what the bridge puts before it.
export function reason(e: unknown) {
  return String(e).replace(/^(bad request|error):\s*/i, "");
}

/// The site a source is on, without "www.".
export function sourceSite(url: string) {
  try { return new URL(url).hostname.replace(/^www\./, ""); } catch { return ""; }
}
