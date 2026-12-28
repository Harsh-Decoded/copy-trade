import { expect, it } from 'vitest'
import type { LogLine, WhoFilter } from '@/lib/engine/types'
import { detailWords, doneWords, levelWords, openWords, totalWords, whoFilter, whoValue } from './words'

it('keeps the person filter through the list and back', () => {
  const filters: (WhoFilter | null)[] = [null, { kind: 'system' }, { kind: 'person', user_id: 'asha' }, { kind: 'person', user_id: 'system' }]
  for (const who of filters) expect(whoFilter(whoValue(who))).toEqual(who)
})

it('says how many actions there are and their order', () => {
  expect(totalWords(14, { by: 'time', ascending: false })).toBe('14 actions, newest first')
  expect(totalWords(1, { by: 'who', ascending: true })).toBe('1 action, by person, A to Z')
})

it('writes the fields of a log line in words, without those every line has', () => {
  const line: LogLine = {
    offset: 0,
    at: null,
    level: 'WARN',
    event: 'login.refused',
    message: 'Log in refused',
    trace_id: null,
    text: '',
    unreadable: false,
    fields: [
      { name: 'ts', value: '"2026-12-28T05:17:02Z"' },
      { name: 'event', value: '"login.refused"' },
      { name: 'user', value: '"vikram"' },
      { name: 'attempt', value: '5' },
      { name: 'locked_secs', value: '300' },
    ],
  }
  expect(detailWords(line)).toBe('login.refused · user vikram · attempt 5 · locked 300 s')
})

it('names the levels, and shows an unknown one as it is', () => {
  expect(levelWords('WARN')).toEqual({ words: 'Warning', tone: 'warning' })
  expect(levelWords('FATAL')).toEqual({ words: 'FATAL', tone: null })
  expect(levelWords(null).words).toBe('Not known')
})

it('says who marked a problem as done, or that it was solved by itself', () => {
  const problem = { id: 1, at: '2026-12-28T04:00:00Z', mark: { light: 'warn', words: 'Low funds' }, title: '', details: null, to_do: '', step_id: null, done_at: '2026-12-28T04:32:11Z', done_by: 'Vikram Shah' } as const
  expect(doneWords(problem, '2026-12-28')).toBe('Vikram Shah, 10:02:11 IST')
  expect(doneWords({ ...problem, done_by: null }, '2026-12-29')).toBe('By itself, 28 Dec, 10:02:11 IST')
  expect([0, 1, 2].map((n) => openWords(n).split('.')[0])).toEqual(['None is open', '1 is open', '2 are open'])
})
