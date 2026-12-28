import { expect, it } from 'vitest'
import type { MirroringView, RunView } from '@/lib/engine/mirroring'
import { didWords, runNote, runSentence, seconds } from './words'

const TODAY = '2026-12-28'
const run = (part: Partial<RunView>): RunView => ({ mode: 'test', run: 'running', since: '2026-12-28T05:00:55Z', by: 'Asha Mehta', words: null, latest: null, ...part })
const view = (part: Partial<RunView>, more: Partial<MirroringView> = {}): MirroringView => ({
  run: run(part),
  clients_on: 0,
  clients: [],
  total: '0.00',
  positions: 0,
  missed_in_pause: 0,
  read_after_ms: null,
  counts: { steps: 0, orders: 0, filled: 0, missed: 0, left_open: 0 },
  steps: [],
  ...more,
})

it('says under the title what mirroring does, and in TEST that orders are pretend', () => {
  expect(runSentence(run({}), TODAY)).toBe('TEST: orders are pretend, nothing goes to the broker. Running since 10:30:55 IST.')
  expect(runSentence(run({ run: 'paused' }), TODAY)).toBe('TEST. Paused since 10:30:55 IST by Asha Mehta. Nothing is mirrored, exits included.')
  expect(runSentence(run({ run: 'stopped' }), TODAY)).toContain('nothing is mirrored')
  expect(runSentence(run({}), '2026-12-29')).toContain('28 Dec, 10:30:55 IST')
})

it('tells of a pause that lasts, with the trades that were not mirrored', () => {
  expect(runNote(view({ run: 'paused' }, { missed_in_pause: 2 }), TODAY)).toEqual({
    tone: 'warning',
    title: 'Mirroring is paused: exits are not sent either',
    text: 'Asha Mehta paused it at 10:30:55 IST. 2 trades of the masters were not mirrored since then.',
  })
  expect(runNote(view({ run: 'paused' }), TODAY)?.text).toContain('No trade was missed')
})

it('tells after a restart that mirroring is stopped, in red while clients hold positions', () => {
  const words = 'The app was closed'
  expect(runNote(view({ run: 'stopped', by: null, words }, { positions: 1 }), TODAY)).toMatchObject({ tone: 'bad', title: 'The app was closed, and mirroring is stopped' })
  expect(runNote(view({ run: 'stopped', by: null, words }), TODAY)?.tone).toBe('warning')
  // A person stopped it: nothing to explain.
  expect(runNote(view({ run: 'stopped' }), TODAY)).toBeNull()
  expect(runNote(view({}), TODAY)).toBeNull()
})

it('writes seconds and what a master did', () => {
  expect([80, 1_140, 61_000, 4_000_000].map(seconds)).toEqual(['0.1 s', '1.1 s', '61.0 s', '4000 s'])
  expect(didWords({ side: 'buy', units: 1500 })).toBe('bought 1,500')
  expect(didWords({ side: 'both', units: 20 })).toBe('bought and sold 20')
})
