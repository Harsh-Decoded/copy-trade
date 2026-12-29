import { describe, expect, it } from 'vitest'
import type { ClientPositions, Line, PositionRow, PositionsView, Standing } from '@/lib/engine/corrections'
import { byClient, compared, isOnlyCounted, lotsWords, mayClose, mayCorrect, mayForget, notShownWords, ordersOf, outcomeOf, rowWords, sendWords, standingWords, whyWords, withPricesOf } from './words'

const row = (key: string, should: number | null, has: number | null, standing: Standing = { is: 'matches' }): PositionRow => ({
  key,
  is_own: standing.is === 'clients_own',
  contract: 'NIFTY 29 Dec 2026 FUT',
  product: 'nrml',
  should,
  has,
  counted: standing.is === 'clients_own' ? 0 : (has ?? 0),
  average: null,
  last_price: null,
  result: '0.00',
  standing,
})
const client = (id: number, name: string, rows: PositionRow[], change: Partial<ClientPositions> = {}): ClientPositions => ({
  id,
  name,
  account: `TC010${id}`,
  size: '1x',
  read_at: null,
  not_read: null,
  total: '0.00',
  rows,
  not_shown: 0,
  ...change,
})
const view = (clients: ClientPositions[]): PositionsView => ({
  mode: 'live',
  masters: [{ id: 1, name: 'Main' }],
  master_id: 1,
  rows: [{ key: 'nf', contract: 'NIFTY 29 Dec 2026 FUT', product: 'nrml', units: 130 }],
  clients,
  total: '0.00',
  is_any_open: false,
  master_differs: null,
})
const line = (change: Partial<Line> = {}): Line => ({
  master_id: 1,
  client_id: 1,
  client: 'Kiran Rao',
  account: 'TC0101',
  size: '1x',
  key: 'nf',
  contract: 'NIFTY 29 Dec 2026 FUT',
  product: 'nrml',
  master: 130,
  from: 65,
  to: 130,
  standing: { is: 'missing', units: 65 },
  result: '0.00',
  order: { side: 'buy', units: 65, lots: 1, orders: 1, limit: '1', last_price: '1' },
  refused: null,
  ...change,
})

const words = (clients: ClientPositions[]) => {
  const v = view(clients)
  return rowWords(compared(v)[0]!, v.clients).words
}

describe('the state of a contract over all clients', () => {
  const missing = row('nf', 130, 65, { is: 'missing', units: 65 })
  it('names the client with the only difference', () => {
    expect(words([client(1, 'Kiran Rao', [missing]), client(2, 'Meera Joshi', [row('nf', 130, 130)])])).toBe('Kiran Rao: 65 missing')
  })
  it('counts several, and puts a difference before everything else', () => {
    expect(words([client(1, 'A', [missing]), client(2, 'B', [missing]), client(3, 'C', [], { not_read: { since: null, words: '' } })])).toBe('2 clients differ')
  })
  it('says that a part is not read, that an order is on its way, and that a client waits', () => {
    expect(words([client(1, 'A', [row('nf', 130, 130)]), client(2, 'B', [], { not_read: { since: null, words: '' } })])).toBe('Partly read')
    expect(words([client(1, 'A', [row('nf', 130, 65, { is: 'on_its_way' })])])).toBe('Order on its way')
    expect(words([client(1, 'A', [row('nf', 130, 0, { is: 'waits', why: 'missed' })])])).toBe('1 client waits')
    expect(words([client(1, 'A', [row('nf', 130, 130)]), client(2, 'B', [])])).toBe('Matches')
  })
  it('never calls it a match while a client holds what is not mirrored, not listed or not read', () => {
    const left = row('nf', null, 65, { is: 'not_mirrored' })
    expect(words([client(1, 'Asha', [left]), client(2, 'B', [row('nf', 0, 0)])])).toBe('Asha: not mirrored any more')
    expect(words([client(1, 'A', [left]), client(2, 'B', [left])])).toBe('2 clients: not mirrored any more')
    expect(words([client(1, 'A', [row('nf', null, 65, { is: 'not_listed' })])])).toBe('Not in today’s contract list')
    expect(words([client(1, 'A', [row('nf', 130, null, { is: 'not_read' })])])).toBe('Partly read')
    expect(words([client(1, 'A', []), client(2, 'B', [row('nf', null, 0)])])).toBe('Not mirrored')
  })
})

it('offers Correct for a difference and for a client that waits, never for what the client opened alone', () => {
  expect(mayCorrect(row('nf', 130, 0, { is: 'waits', why: 'closed_by_hand' }))).toBe(true)
  expect(mayCorrect(row('nf', 0, 0, { is: 'waits', why: 'closed_by_hand' }))).toBe(false)
  expect(mayCorrect(row('nf', null, 65, { is: 'clients_own' }))).toBe(false)
  expect(mayCorrect(row('nf', 130, 130))).toBe(false)
  expect(mayClose(row('nf', null, 65, { is: 'clients_own' }))).toBe(true)
  expect(mayClose(row('nf', 130, 65, { is: 'on_its_way' }))).toBe(false)
  expect(mayClose(row('nf', 130, 65, { is: 'not_read' }))).toBe(false)
  expect(mayClose(row('nf', 130, 0))).toBe(false)
})

it('offers "I closed this myself" only for what the app counts', () => {
  const closedOutside = { ...row('nf', 130, 0, { is: 'missing', units: 130 }), counted: 130 }
  expect(mayForget(closedOutside, 'correct')).toBe(true)
  expect(mayForget(row('nf', 130, 130), 'close')).toBe(true)
  expect(mayForget({ ...row('nf', 0, 65, { is: 'too_many', units: 65 }), counted: 0 }, 'correct')).toBe(false)
  expect(mayForget(row('nf', null, 65, { is: 'clients_own' }), 'close')).toBe(false)
})

it('offers "I closed this myself" on the row when nothing else is left to press', () => {
  const closedOutside = { ...row('nf', null, 0, { is: 'not_mirrored' }), counted: 65 }
  expect(isOnlyCounted(closedOutside)).toBe(true)
  expect(isOnlyCounted({ ...closedOutside, has: 65 })).toBe(false)
  expect(isOnlyCounted({ ...row('nf', 0, 0, { is: 'count_differs', counted: 65 }), counted: 65 })).toBe(false)
})

it('follows the price in the question, never the quantity', () => {
  const later = (change: Partial<Line>) => line({ order: { ...line().order!, limit: '2' }, ...change })
  expect(withPricesOf([line()], [later({})])[0]!.order!.limit).toBe('2')
  expect(withPricesOf([line()], [later({ from: 0 })])).toEqual([line()])
  expect(withPricesOf([line()], [])).toEqual([line()])
  expect(withPricesOf([line()], [line({ order: null, refused: 'There is no live price for it.' })])[0]!.refused).toBe('There is no live price for it.')
})

it('says what the new position is compared with the master', () => {
  expect(whyWords({ to: 0, master: 0, size: '2x' })).toBe('the master is out')
  expect(whyWords({ to: -480, master: -240, size: '2x' })).toBe('twice the master’s −240')
  expect(whyWords({ to: 65, master: 130, size: '0.5x' })).toBe('0.5x the master’s +130')
  expect(whyWords({ to: 130, master: 130, size: '1x' })).toBe('the same as the master')
})

it('says on the button how many orders go out and that they are real', () => {
  expect(sendWords(1, 'live')).toBe('Send real order')
  expect(sendWords(19, 'live')).toBe('Send 19 real orders')
  expect(sendWords(2, 'test')).toBe('Send 2 pretend orders')
  expect(sendWords(0, 'live')).toBe('Set the count, send nothing')
  expect(ordersOf([line(), line({ refused: 'No price.' }), line({ order: { ...line().order!, orders: 2 } })])).toBe(3)
  expect(lotsWords({ ...line().order!, lots: 40, orders: 2 }, 'nrml')).toBe('40 lots, NRML, in 2 orders')
})

describe('what became of an order', () => {
  const sent = { client_id: 1, key: 'nf', outcome: 'sent' as const, words: null }
  const after = (r?: PositionRow) => outcomeOf('correct', line(), sent, [client(1, 'Kiran Rao', r ? [r] : [])]).words
  it('is on its way until positions from after it say more', () => {
    expect(outcomeOf('correct', line(), sent, undefined).words).toBe('On its way')
    expect(after(row('nf', 130, 65, { is: 'on_its_way' }))).toBe('On its way')
    expect(after(row('nf', 130, 65, { is: 'not_read' }))).toBe('On its way')
  })
  it('is corrected or closed when the client has it, and not done when nothing is on its way any more', () => {
    expect(after(row('nf', 130, 130))).toBe('Corrected')
    expect(after(row('nf', 130, 65, { is: 'missing', units: 65 }))).toBe('Not done')
    expect(outcomeOf('close', line({ to: 0 }), sent, [client(1, 'Kiran Rao', [])])).toMatchObject({ words: 'Closed', isDone: true })
    expect(outcomeOf('close', line({ to: 0 }), sent, [client(2, 'Of another master', [])]).words).toBe('On its way')
  })
  it('gives the reason when nothing was sent', () => {
    expect(outcomeOf('correct', line({ refused: 'There is no live price for it.' }), undefined, undefined).todo).toBe('There is no live price for it.')
    expect(outcomeOf('correct', line(), { ...sent, outcome: 'changed' }, undefined)).toMatchObject({ words: 'Not sent', isDone: false })
  })
})

it('says that the broker has rows that the page has no place for', () => {
  expect(notShownWords({ not_shown: 1, name: 'Kiran Rao' })).toMatch(/^1 more row of the broker for Kiran Rao is not shown: /)
  expect(notShownWords({ not_shown: 3, name: 'Kiran Rao' })).toMatch(/^3 more rows of the broker for Kiran Rao are not shown: /)
})

it('says every standing in words', () => {
  expect(standingWords({ is: 'too_many', units: 1250 }).words).toBe('1,250 too many')
  expect(standingWords({ is: 'count_differs', counted: 0 }).words).toBe('The app counts 0')
  expect(standingWords({ is: 'waits', why: 'missed' }).tone).toBe('warning')
})

it('keeps the clients in their order', () => {
  expect(byClient([2, 1, 2], (n) => n)).toEqual([[2, 2], [1]])
})
