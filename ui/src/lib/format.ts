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

/** `Reading` from `reading`. */
export const capital = (words: string): string => words.charAt(0).toUpperCase() + words.slice(1)

/** `+1,250`, `−65`, `0`: grouped as in India, always with its sign. */
export function signed(n: number): string {
  if (n === 0) return '0'
  return `${n > 0 ? '+' : '−'}${Math.abs(n).toLocaleString('en-IN')}`
}

/** `25,948.20` from the engine's exact `25948.20`: never through a binary fraction. */
export function price(exact: string): string {
  const [whole = '', part] = exact.split('.')
  const grouped = BigInt(whole).toLocaleString('en-IN')
  return part ? `${grouped}.${part}` : grouped
}

/** `₹4,85,000` from the engine's exact `485000.75`: whole rupees, as funds are read at a glance. */
export function rupees(exact: string): string {
  const whole = BigInt(exact.split('.')[0] || '0')
  return `${whole < 0n ? '−' : ''}₹${(whole < 0n ? -whole : whole).toLocaleString('en-IN')}`
}

/** `−₹5,020`, `+₹8,000`, `₹0` from the engine's exact `-5020.50`: a result in whole rupees, always with its sign. */
export function signedRupees(exact: string): string {
  const whole = BigInt(exact.replace('-', '').split('.')[0] || '0')
  if (whole === 0n) return '₹0'
  return `${exact.startsWith('-') ? '−' : '+'}₹${whole.toLocaleString('en-IN')}`
}

/** `+4,120.50`, `−527.75`, `0.00` from the engine's exact `4120.50`: a result to the paisa, always with its sign. */
export function signedMoney(exact: string): string {
  const words = price(exact.replace('-', ''))
  if (/^[0.]*$/.test(words)) return words
  return `${exact.startsWith('-') ? '−' : '+'}${words}`
}

/** `Monday 28 December 2026` from `2026-12-28`. */
export function fmtLongDay(day: string): string {
  const parts = new Intl.DateTimeFormat('en-IN', { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric', timeZone: 'UTC' }).formatToParts(new Date(`${day}T00:00:00Z`))
  const of = (type: Intl.DateTimeFormatPartTypes) => parts.find((p) => p.type === type)?.value ?? ''
  return `${of('weekday')} ${of('day')} ${of('month')} ${of('year')}`
}

/** `29 Dec 2026` from `2026-12-29`. */
export function fmtDay(day: string): string {
  const [year = '', month = '1', date = '1'] = day.split('-')
  return `${Number(date)} ${MONTHS[Number(month) - 1]} ${year}`
}

/** `10:46:31 IST`, and with its day when that is not `today`. */
export const fmtWhen = (at: Instant, today: string): string => (istDay(at) === today ? fmtClock(at) : `${fmtDayTime(at)} IST`)
