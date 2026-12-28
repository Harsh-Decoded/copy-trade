import { expect, it } from 'vitest'
import { clockWords, noticeWords } from './words'

it('says how far the clock of this PC is off', () => {
  expect([null, 400, -1_260, 30].map(clockWords)).toEqual([
    'Not known yet',
    '0.4 seconds behind the exchange',
    '1.3 seconds ahead of the exchange',
    'The same as the exchange',
  ])
})

it('says why the app stopped logging in and what to do', () => {
  const words = noticeWords({ about: 'stopped', since: '2026-12-28T10:44:17+05:30' }, '2026-12-28')
  expect(words).toMatchObject({ tone: 'bad', title: 'No new prices since 10:44:17 IST' })
  expect(words.text).toContain('Close the other program, then press Connect again.')
})
