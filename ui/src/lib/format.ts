// One clock: IST. Every time the window shows goes through here; the PC's own time zone is never shown. IST is UTC+05:30
// all year, so the offset is fixed.
const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec']
const DAYS = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat']
const IST_OFFSET_MS = 330 * 60_000
const p2 = (n: number) => String(n).padStart(2, '0')
const p3 = (n: number) => String(n).padStart(3, '0')

/** An RFC 3339 time from the engine, or milliseconds since 1970. */
export type Instant = string | number

/**
 * Milliseconds since 1970. The engine writes up to nine digits of a second; they are cut to three, since not every
 * webview's Date reads more.
 */
export function toMs(at: Instant): number {
  if (typeof at === 'number') return at
  const m = /^(.+T\d{2}:\d{2}:\d{2})(?:\.(\d+))?(Z|[+-]\d{2}:\d{2})$/i.exec(at)
  if (!m) return Date.parse(at)
  return Date.parse(`${m[1]}.${(m[2] ?? '').slice(0, 3).padEnd(3, '0')}${m[3]}`)
}

function parts(at: Instant) {
  const t = new Date(toMs(at) + IST_OFFSET_MS)
  return {
    year: t.getUTCFullYear(),
    month: t.getUTCMonth(),
    day: t.getUTCDate(),
    weekday: t.getUTCDay(),
    time: `${p2(t.getUTCHours())}:${p2(t.getUTCMinutes())}:${p2(t.getUTCSeconds())}`,
    ms: t.getUTCMilliseconds(),
  }
}

/** `10:50:31`, in a column whose head says IST or next to words that do. */
export const fmtTime = (at: Instant): string => parts(at).time

/** `10:50:31.204`. */
export function fmtTimeMs(at: Instant): string {
  const x = parts(at)
  return `${x.time}.${p3(x.ms)}`
}

/** `10:52`. */
export const fmtHm = (at: Instant): string => parts(at).time.slice(0, 5)

/** `10:50:31 IST`. */
export const fmtClock = (at: Instant): string => `${parts(at).time} IST`

/** `28 Dec, 10:41:05`: the last log in, in a column headed IST. */
export function fmtDayTime(at: Instant): string {
  const x = parts(at)
  return `${x.day} ${MONTHS[x.month]}, ${x.time}`
}

/** `Mon 28 Dec 2026`. */
export function fmtDate(at: Instant): string {
  const x = parts(at)
  return `${DAYS[x.weekday]} ${x.day} ${MONTHS[x.month]} ${x.year}`
}

/** The IST day, `2026-12-28`, as the engine writes days. */
export function istDay(at: Instant): string {
  const x = parts(at)
  return `${x.year}-${p2(x.month + 1)}-${p2(x.day)}`
}

/** `Mon 28 Dec` from `2026-12-28`; with the year when it is not the year of `today`. */
export function fmtShortDay(day: string, today: string): string {
  const [year = '', month = '1', date = '1'] = day.split('-')
  const weekday = new Date(Date.UTC(Number(year), Number(month) - 1, Number(date))).getUTCDay()
  const words = `${DAYS[weekday]} ${Number(date)} ${MONTHS[Number(month) - 1]}`
  return today.startsWith(year) ? words : `${words} ${year}`
}

/** `Today, Mon 28 Dec`. */
export const fmtPickedDay = (day: string, today: string): string =>
  day === today ? `Today, ${fmtShortDay(day, today)}` : fmtShortDay(day, today)

/** `1 user`, `4 users`; thousands grouped as in India. */
export const count = (n: number, one: string, many = `${one}s`): string =>
  `${n.toLocaleString('en-IN')} ${n === 1 ? one : many}`
