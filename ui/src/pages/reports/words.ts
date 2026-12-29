// The page Reports in words: the line under its title, the chips, and what it says while there is no report.
import type { Tone } from '@/components/app/badges'
import { MODE } from '@/components/run/words'
import type { DayProblem, Missed, Report, Reports } from '@/lib/engine/reports'
import { fmtClock, fmtDayTime, fmtHm, fmtLongDay, fmtShortDay, istDay } from '@/lib/format'

/** `TEST, Monday 28 December 2026. Made by itself at 16:00:03 IST.` */
export function madeWords({ day, mode }: Pick<Reports, 'day' | 'mode'>, { made_at, made_by, is_late }: Report): string {
  const by = made_by ? `by ${made_by}` : 'by itself'
  const at = istDay(made_at) === day ? `at ${fmtClock(made_at)}` : `on ${fmtDayTime(made_at)} IST`
  return `${MODE[mode]}, ${fmtLongDay(day)}. Made ${by} ${at}${is_late ? ', later than its time' : ''}.`
}

/** What a person must know before reading the numbers. */
export function reportNote({ day, today, report_at, is_trading_day }: Reports, { made_at, is_of_whole_day, content }: Report): { title: string; text: string } | null {
  const prices = !content.has_live_prices && content.open.length > 0 ? 'The open results use the last prices that the app saw on that day.' : ''
  if (!is_of_whole_day) {
    // Without a client, or on a day without trading, the app makes none by itself.
    const comes = day === today && is_trading_day && report_at && content.clients.length > 0
    const parts = [`It holds everything until ${fmtClock(made_at)}.`, comes && `The report of ${report_at} IST replaces it.`, prices]
    return { title: 'The day was not over when this report was made', text: parts.filter(Boolean).join(' ') }
  }
  return prices ? { title: 'Market Data gave no live prices', text: prices } : null
}

/** What `Still open` leaves out. */
export function closedByBroker(positions: number): string | null {
  if (positions === 0) return null
  const what = positions === 1 ? '1 intraday position is' : `${positions.toLocaleString('en-IN')} intraday positions are`
  return `${what} not here: the broker closes them at the end of the day. The open results count them at the last price.`
}

/** `50, 1 not filled` on its tone. */
export function chips({ counts }: Report['content']): { name: string; tone: Tone; words: string }[] {
  const chip = (name: string, all: number, bad: number, tone: Tone, what: string) => ({
    name,
    tone: bad > 0 ? tone : all > 0 ? ('ok' as const) : ('neutral' as const),
    words: bad > 0 ? `${all.toLocaleString('en-IN')}, ${bad.toLocaleString('en-IN')} ${what}` : all > 0 ? all.toLocaleString('en-IN') : 'None',
  })
  return [
    chip('Orders', counts.orders, counts.orders - counts.filled, 'warning', 'not filled'),
    chip('Master trades', counts.master_trades, counts.not_mirrored, 'warning', 'not mirrored'),
  ]
}

export function problemsChip({ counts, problems }: Report['content']): { tone: Tone; words: string } {
  if (counts.problems_open > 0) return { tone: 'bad', words: `${counts.problems_open} not dealt with` }
  return problems.length > 0 ? { tone: 'ok', words: `${problems.length}, all dealt with` } : { tone: 'ok', words: 'None' }
}

/** Who dealt with a problem, and when. */
export function dealtWith({ done_at, done_by, at }: DayProblem): string {
  if (!done_at) return 'No'
  const when = istDay(done_at) === istDay(at) ? fmtHm(done_at) : fmtDayTime(done_at).slice(0, -3)
  return `${done_by ?? 'By itself'}, ${when}`
}

/** `Bought 20`, `Bought 20, sold 40`. */
export function missedTrade({ bought, sold }: Missed): string {
  const parts = [bought > 0 && `bought ${bought.toLocaleString('en-IN')}`, sold > 0 && `sold ${sold.toLocaleString('en-IN')}`].filter(Boolean).join(', ')
  return parts.charAt(0).toUpperCase() + parts.slice(1)
}

/** `500 missing`, `65 too many`; null when the client has what it should. */
export function difference(has: number, shouldHave: number): string | null {
  if (has === shouldHave) return null
  if (has * shouldHave < 0) return 'on the wrong side'
  const units = Math.abs(shouldHave - has).toLocaleString('en-IN')
  return `${units} ${Math.abs(has) < Math.abs(shouldHave) ? 'missing' : 'too many'}`
}

/** What the page says when the day has no report. */
export function noReport({ day, today, report_at, is_trading_day, days }: Reports, now: number): { title: string; text: string } {
  if (day !== today) {
    return { title: `There is no report of ${fmtShortDay(day, today)}`, text: 'The app makes one for every trading day on which it ran and had a client.' }
  }
  if (!is_trading_day) return { title: 'Today is not a trading day', text: 'The exchanges are closed, so the app makes no report by itself.' }
  if (!report_at) return { title: 'The end-of-day report is switched off', text: 'Settings, End of day switches it on. A report made now shows the day until now.' }
  if (fmtHm(now) < report_at) {
    return {
      title: `The report of today comes at ${report_at} IST`,
      text: `The day is not over. A report made now shows the day until now, and the one at ${report_at} replaces it.`,
    }
  }
  const first = days.length === 0 ? ' An office without a client has none.' : ''
  return { title: 'The report of today is not there yet', text: `The app makes it as soon as it has the last prices, within a few minutes.${first}` }
}
