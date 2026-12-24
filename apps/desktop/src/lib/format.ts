const time = new Intl.DateTimeFormat(undefined, { hour: "numeric", minute: "2-digit" });
const day = new Intl.DateTimeFormat(undefined, { month: "short", day: "numeric" });
const full = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });

function startOfDay(ms: number) {
  const d = new Date(ms);
  d.setHours(0, 0, 0, 0);
  return d.getTime();
}

/** "now", "5m", "14:05" (today), "Dec 21" (earlier): compact list timestamps. */
export function shortTime(ms: number, now = Date.now()) {
  const diff = now - ms;
  if (diff < 60_000 && diff > -60_000) return "now";
  if (diff > 0 && diff < 3_600_000) return `${Math.round(diff / 60_000)}m`;
  if (ms >= startOfDay(now)) return time.format(ms);
  return day.format(ms);
}

export function fullTime(ms: number) {
  return full.format(ms);
}

/** "just now", "2 min ago", "at 14:05", "yesterday", "on Dec 21": time inside a sentence. */
export function ago(ms: number, now = Date.now()) {
  const diff = now - ms;
  if (diff < 60_000) return "just now";
  if (diff < 3_600_000) return `${Math.round(diff / 60_000)} min ago`;
  const today = startOfDay(now);
  if (ms >= today) return `at ${time.format(ms)}`;
  if (ms >= today - 86_400_000) return "yesterday";
  return `on ${day.format(ms)}`;
}

/** "Today", "Yesterday" or "Earlier". */
export function dayGroup(ms: number, now = Date.now()) {
  const today = startOfDay(now);
  if (ms >= today) return "Today";
  if (ms >= today - 86_400_000) return "Yesterday";
  return "Earlier";
}

const number = new Intl.NumberFormat();

export function count(n: number, one: string, many = `${one}s`) {
  return `${number.format(n)} ${n === 1 ? one : many}`;
}
