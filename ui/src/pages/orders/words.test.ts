import { expect, it } from 'vitest'
import { dayWords, underResult } from './words'

it('sums the day up, gaps last', () => {
  expect(dayWords({ steps: 8, orders: 23, filled: 23, missed: 2, left_open: 4 }, 'test')).toBe('8 master trades. 23 pretend orders, all filled; 2 entries missed, 4 exits left open.')
  expect(dayWords({ steps: 1, orders: 3, filled: 2, missed: 0, left_open: 0 }, 'live')).toBe('1 master trade. 3 orders, 2 filled.')
  expect(dayWords({ steps: 1, orders: 0, filled: 0, missed: 1, left_open: 0 }, 'test')).toBe('1 master trade. No orders; 1 entry missed.')
  expect(dayWords({ steps: 0, orders: 0, filled: 0, missed: 0, left_open: 0 }, 'test')).toBe('No trade of a master on this day.')
})

it('gives the reason under a result before how fast it was', () => {
  const result = { client_id: 1, client: 'Kiran Rao', size: '1x', mark: { light: 'ok', words: 'Filled' }, units: 65, filled_after_ms: 210, words: null } as const
  expect(underResult(result)).toBe('0.2 s after reading')
  expect(underResult({ ...result, words: 'BSE F&O is off' })).toBe('BSE F&O is off')
  expect(underResult({ ...result, filled_after_ms: null })).toBe('')
})
