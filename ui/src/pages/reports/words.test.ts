import { describe, expect, it } from 'vitest'
import type { Report, Reports } from '@/lib/engine/reports'
import { chips, closedByBroker, dealtWith, difference, madeWords, missedTrade, noReport, problemsChip, reportNote } from './words'

const counts = { orders: 50, filled: 49, master_trades: 16, not_mirrored: 1, problems_open: 1 }
const report = (o: Partial<Report> = {}, content: Partial<Report['content']> = {}): Report => ({
  made_at: '2026-12-28T10:30:03Z',
  made_by: null,
  is_late: false,
  is_of_whole_day: true,
  content: { clients: [], total: { booked: '0.00', open: '0.00', total: '0.00' }, open: [], closed_by_broker: 0, problems: [], not_mirrored: [], counts, has_live_prices: true, ...content },
  file: null,
  file_problem: null,
  ...o,
})
const view = (o: Partial<Reports> = {}): Reports => ({
  today: '2026-12-28',
  day: '2026-12-28',
  mode: 'test',
  modes: ['test'],
  days: [],
  report: null,
  report_at: '16:00',
  is_trading_day: true,
  ...o,
})
const at = (time: string) => Date.parse(`2026-12-28T${time}+05:30`)

describe('the line under the title', () => {
  it('says by whom and when the report was made', () => {
    expect(madeWords(view(), report())).toBe('TEST, Monday 28 December 2026. Made by itself at 16:00:03 IST.')
    expect(madeWords(view(), report({ made_by: 'Asha Mehta' }))).toBe('TEST, Monday 28 December 2026. Made by Asha Mehta at 16:00:03 IST.')
  })

  it('names the other day of a report that came later', () => {
    const late = report({ made_at: '2026-12-29T03:15:00Z', is_late: true })
    expect(madeWords(view(), late)).toBe('TEST, Monday 28 December 2026. Made by itself on 29 Dec, 08:45:00 IST, later than its time.')
  })
})

it('says first what makes the numbers less than final', () => {
  expect(reportNote(view(), report())).toBeNull()
  const clients = [{ name: 'Kiran Rao', account: 'TC0101', masters: ['Dealer'], orders: 2, filled: 2, money: { booked: '0.00', open: '0.00', total: '0.00' }, is_complete: true }]
  const part = { made_at: '2026-12-28T05:10:00Z', is_of_whole_day: false }
  const early = report(part, { clients })
  expect(reportNote(view(), early)?.text).toBe('It holds everything until 10:40:00 IST. The report of 16:00 IST replaces it.')
  const alone = 'It holds everything until 10:40:00 IST.'
  expect(reportNote(view({ report_at: null }), early)?.text).toBe(alone)
  expect(reportNote(view({ is_trading_day: false }), early)?.text, 'none comes on a holiday').toBe(alone)
  expect(reportNote(view(), report(part))?.text, 'none comes without a client').toBe(alone)
  const open = [{ client: 'Kiran Rao', master: 'Dealer', contract: 'NIFTY', segment: 'NSEFO', product: 'NRML', has: 65, should_have: 65, why: null, price: null, open: null }]
  expect(reportNote(view(), report({}, { has_live_prices: false, open }))?.title).toBe('Market Data gave no live prices')
  expect(reportNote(view({ report_at: null }), report(part, { has_live_prices: false, open }))?.text).toBe(`${alone} The open results use the last prices that the app saw on that day.`)
  expect(reportNote(view(), report({}, { has_live_prices: false })), 'nobody holds anything').toBeNull()
})

it('says which positions it leaves to the broker', () => {
  expect([0, 1, 1200].map((n) => closedByBroker(n)?.split(':')[0])).toEqual([undefined, '1 intraday position is not here', '1,200 intraday positions are not here'])
})

it('shows what did not work in the chips', () => {
  expect(chips(report().content).map((c) => [c.words, c.tone])).toEqual([
    ['50, 1 not filled', 'warning'],
    ['16, 1 not mirrored', 'warning'],
  ])
  const quiet = report({}, { counts: { orders: 0, filled: 0, master_trades: 3, not_mirrored: 0, problems_open: 0 } }).content
  expect(chips(quiet).map((c) => [c.words, c.tone])).toEqual([
    ['None', 'neutral'],
    ['3', 'ok'],
  ])
  expect(problemsChip(report().content)).toEqual({ tone: 'bad', words: '1 not dealt with' })
  expect(problemsChip(quiet)).toEqual({ tone: 'ok', words: 'None' })
})

it('says who dealt with a problem', () => {
  const problem = { at: '2026-12-28T05:14:17Z', is_red: true, title: 'No prices', details: null, done_at: null, done_by: null }
  expect(dealtWith(problem)).toBe('No')
  expect(dealtWith({ ...problem, done_at: '2026-12-28T05:16:00Z', done_by: 'Vikram' })).toBe('Vikram, 10:46')
  expect(dealtWith({ ...problem, done_at: '2026-12-29T03:46:00Z' })).toBe('By itself, 29 Dec, 09:16')
})

it('says how far a client is from what it should have', () => {
  expect([[1000, 1500], [-65, 0], [-390, -390], [-65, -130], [65, -65]].map(([has = 0, should = 0]) => difference(has, should))).toEqual(['500 missing', '65 too many', null, '65 missing', 'on the wrong side'])
  const missed = { at: '', master: 'Dealer', contract: '', bought: 20, sold: 0, reasons: [] }
  expect([missed, { ...missed, sold: 1200 }].map(missedTrade)).toEqual(['Bought 20', 'Bought 20, sold 1,200'])
})

describe('a day without a report', () => {
  it('says when the one of today comes', () => {
    expect(noReport(view(), at('11:00:00')).title).toBe('The report of today comes at 16:00 IST')
    expect(noReport(view(), at('16:00:10')).title).toBe('The report of today is not there yet')
    expect(noReport(view({ report_at: null }), at('11:00:00')).title).toBe('The end-of-day report is switched off')
    expect(noReport(view({ is_trading_day: false }), at('11:00:00')).title).toBe('Today is not a trading day')
  })

  it('names a day of before', () => {
    expect(noReport(view({ day: '2026-12-24' }), at('11:00:00')).title).toBe('There is no report of Thu 24 Dec')
  })
})
