import { expect, it } from 'vitest'
import type { OnItsWay } from '@/lib/engine/mirroring'
import { cancelWords, dayWords, underOrder, underResult, waitWords } from './words'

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

it('tells of an order on its way what it is, how far it got and its number at the broker', () => {
  const order = { client: 'Kiran Rao', contract: 'NIFTY 29 DEC 2026 25000 CE', is_buy: true, units: 1300, filled: 0, price_changes: 0, broker_id: null } as OnItsWay
  expect(cancelWords(order)).toBe('Kiran Rao: buy 1,300 NIFTY 29 DEC 2026 25000 CE')
  expect(underOrder(order)).toBe('')
  expect(underOrder({ ...order, filled: 65, price_changes: 2, broker_id: '41' })).toBe("65 of 1,300 filled, price changed 2 times, number 41 at the broker")
})

it('says why an entry is not among the orders yet', () => {
  expect(waitWords(2, 0)).toBe('2 orders not over yet.')
  expect(waitWords(0, 1)).toBe('1 entry waits for room: only so many opening orders go out in a minute.')
  expect(waitWords(1, 3)).toBe('1 order not over yet. 3 entries wait for room: only so many opening orders go out in a minute.')
})
