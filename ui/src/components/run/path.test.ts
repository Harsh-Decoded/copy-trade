import { expect, it } from 'vitest'
import type { OrderLine } from '@/lib/engine/mirroring'
import { fillWords, orderWords, shouldWords, tradeSource } from './path'

const order: OrderLine = {
  id: 1,
  at: '2026-12-28T05:12:08.330Z',
  ended_at: '2026-12-28T05:12:08.342Z',
  is_buy: true,
  opens: true,
  units: 1800,
  limit: '213.65',
  state: { light: 'ok', words: 'Filled' },
  filled: 1800,
  average: '209.50',
  words: null,
}

it('says in the path what a client should hold and what was sent for it', () => {
  expect(shouldWords(20, 40)).toBe('Should hold +40, holds +20')
  expect(shouldWords(-65, -65)).toBe('Holds −65, as it should')
  expect(orderWords(order, true)).toBe('Pretend order: buy 1,800, limit 213.65')
  expect(orderWords({ ...order, is_buy: false }, false)).toBe('Order: sell 1,800, limit 213.65')
})

it('says how an order ended, and why when it did not fill', () => {
  expect(fillWords(order)).toBe('Filled 1,800 at 209.50 at 10:42:08 IST')
  const refused = { ...order, filled: 0, average: null, state: { light: 'bad', words: 'Refused' } as const, words: 'Margin is short' }
  expect(fillWords(refused)).toBe('Refused at 10:42:08 IST. Margin is short')
  expect(fillWords({ ...order, filled: 0, average: null, ended_at: null, state: { light: 'none', words: 'On its way' } })).toBe('On its way')
})

it('names the line of the file that a trade came from', () => {
  const trade = { at: '', read_at: '', is_buy: true, units: 20, price: '209.30', kind: 'XTS', segment: 'BSE F&O' }
  expect(tradeSource({ ...trade, line: 214, number: '20417' })).toBe('Trade file of XTS, BSE F&O, line 214, trade 20417')
  expect(tradeSource({ ...trade, line: null, number: null })).toBe('Trade file of XTS, BSE F&O')
})

it('names the XTS account and the trade number of a trade that the broker listed', () => {
  const trade = { at: '', read_at: '', is_buy: true, units: 65, price: '212.40', kind: null, segment: 'NSE F&O', line: 3, number: '70000001' }
  expect(tradeSource(trade)).toBe('XTS account, NSE F&O, trade 70000001')
})
