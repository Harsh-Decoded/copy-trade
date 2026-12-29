import { describe, expect, it } from 'vitest'
import type { ClientRisk } from '@/lib/engine/risk'
import { draftOf, passedNow, stateWords, todayWords, typed, used } from './words'

const AT = '2026-12-28T11:32:10+05:30'
const client = (change: Partial<ClientRisk> = {}): ClientRisk => ({
  id: 1,
  name: 'Sanjay Patel',
  account: 'TC0103',
  is_on: true,
  loss: 5000,
  profit: null,
  version: 1,
  loss_now: 5000,
  profit_now: null,
  result: '-4715.00',
  state: { is: 'trading' },
  warned_at: null,
  ...change,
})

it('reads an amount as it is typed', () => {
  expect(['₹10,000', ' 5000 ', '', '-5', '1.5', '0'].map(typed)).toEqual([10000, 5000, null, null, null, null])
})

it('says why a client is stopped and why it is not watched', () => {
  const stopped = client({ state: { is: 'only_closing', side: 'loss', limit: 5000, result: '-5020.00', at: AT } })
  expect(stateWords(stopped)).toEqual({ tone: 'bad', words: 'Only closing', more: '−₹5,020 at 11:32:10' })
  expect(stateWords(client({ state: { is: 'not_watched', since: AT } })).more).toBe('Not known since 11:32:10')
  expect(stateWords(client({ state: { is: 'near', percent: 85 }, warned_at: AT })).more).toBe('Warned at 11:32:10 IST')
  expect(stateWords(client({ is_on: false, state: { is: 'no_limits' } })).words).toBe('Limits off')
  expect(stateWords(client({ state: { is: 'no_limits' } })).words).toBe('No limit set')
})

describe('the form of the limits', () => {
  it('starts switched on for a client that never had limits', () => {
    expect(draftOf(client({ is_on: false, loss: null, version: 0 }))).toMatchObject({ is_on: true, loss: '', profit: '' })
    expect(draftOf(client({ is_on: false })).is_on).toBe(false)
  })
  it('warns when a typed limit is already passed', () => {
    const draft = draftOf(client())
    expect(passedNow({ ...draft, loss: '4,000' }, client())).toBe('₹4,000')
    expect(passedNow({ ...draft, loss: '5,000' }, client())).toBeNull()
    expect(passedNow({ ...draft, loss: '4,000', is_on: false }, client())).toBeNull()
    expect(passedNow({ ...draft, loss: '4,000' }, client({ result: null }))).toBeNull()
    expect(passedNow({ ...draft, loss: '', profit: '900' }, client({ result: '900.00' }))).toBe('₹900')
  })
  it('knows that the limit of today goes on until the normal one is changed', () => {
    const allowed = client({ loss_now: 8000, result: '-6000.00' })
    expect(passedNow({ ...draftOf(allowed), profit: '9,000' }, allowed)).toBeNull()
    expect(passedNow({ ...draftOf(allowed), loss: '5,500' }, allowed)).toBe('₹5,500')
    const noLimit = client({ loss_now: null, result: '-6000.00' })
    expect(passedNow(draftOf(noLimit), noLimit)).toBeNull()
    const off = client({ is_on: false, loss_now: null, result: '-6000.00' })
    expect(passedNow({ ...draftOf(off), is_on: true }, off)).toBe('₹5,000')
  })
})

it('says how the limit of today differs after a client was allowed again', () => {
  expect(todayWords(5000, 8000, true)).toBe('normally ₹5,000')
  expect(todayWords(5000, null, true)).toBe('none today')
  expect(todayWords(5000, 5000, true)).toBeNull()
  expect(todayWords(5000, null, false)).toBeNull()
  expect([todayWords(5000, 8000, false), todayWords(null, 8000, true)]).toEqual(['only today', 'only today'])
})

it('fills the bar on the side of the result, up to its limit', () => {
  expect(used(client({ result: '-2500.00' }))).toEqual({ side: 'loss', part: 0.5 })
  expect(used(client({ result: '-9000.00' }))).toEqual({ side: 'loss', part: 1 })
  expect(used(client({ result: '300.00' }))).toBeNull()
  expect(used(client({ result: null }))).toBeNull()
})
