import { expect, it } from 'vitest'
import type { DownloadLook } from '@/lib/engine/reports'
import { firstDraft, lookWords, missingDays } from './draft'

const look = (o: Partial<DownloadLook>): DownloadLook => ({ modes: ['test'], trading_days: 1, rows: 1, wrong: {}, today: '2026-12-28', ...o })

it('begins with what the page shows', () => {
  expect(firstDraft(['orders', 'trades'], '2026-12-24')).toEqual({ orders: true, trades: true, positions: false, actions: false, from: '2026-12-24', to: '2026-12-24', mode: 'test' })
})

it('says how much there is, and nothing while something is wrong', () => {
  expect(lookWords(look({ trading_days: 5, rows: 1204 }))).toBe('5 trading days, 1,204 rows')
  expect(lookWords(look({}))).toBe('1 trading day, 1 row')
  expect(lookWords(look({ rows: 0, wrong: { what: 'Tick at least one.' } }))).toBe('Nothing to save yet')
  expect(lookWords(undefined)).toBe('Counting the rows')
})

it('asks for a day that is missing', () => {
  expect(missingDays(firstDraft([], '2026-12-28'))).toEqual({})
  expect(missingDays({ ...firstDraft([], ''), to: '2026-12-28' })).toEqual({ from: 'Choose a day.' })
})
