import { describe, expect, it } from 'vitest'
import type { InstrumentRow, InstrumentsView } from '@/lib/engine/types'
import { aboutWords, foundWords, notListedWords } from './words'

const view = (over: Partial<InstrumentsView>): InstrumentsView => ({
  day: '2026-12-28',
  loaded_at: '2026-12-28T08:31:12+05:30',
  total: 130_140,
  found: 1_946,
  rows: Array<InstrumentRow>(200),
  not_listed: [],
  ...over,
})

it('says which list is used, and that yesterday’s is not', () => {
  expect(aboutWords(view({}))).toBe('1,30,140 contracts in the list of 28 Dec 2026, loaded at 08:31:12 IST.')
  expect(aboutWords(view({ loaded_at: null }))).toMatch(/^No list of 28 Dec 2026 yet\./)
})

it('says when more was found than is shown', () => {
  expect(foundWords(view({}))).toBe('First 200 of 1,946')
  expect(foundWords(view({ rows: Array<InstrumentRow>(1), found: 1 }))).toBe('1 contract')
})

describe('contracts of the master that are not in the list', () => {
  it('has nothing to say when all are known', () => expect(notListedWords([])).toBeNull())
  it('says that one would not be mirrored', () => {
    expect(notListedWords(['NIFTY 29 Dec 2099 26000 CE'])).toEqual({
      title: '1 contract of the master is not in today’s list',
      text: 'NIFTY 29 Dec 2099 26000 CE: the lot size is not known, so it would not be mirrored to any client.',
    })
  })
  it('names the first and counts the rest', () => {
    expect(notListedWords(['A', 'B', 'C', 'D', 'E'])).toEqual({
      title: '5 contracts of the master are not in today’s list',
      text: 'A, B, C and 2 more: the lot sizes are not known, so they would not be mirrored to any client.',
    })
  })
})
