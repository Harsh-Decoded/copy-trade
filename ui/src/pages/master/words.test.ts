import { describe, expect, it } from 'vitest'
import type { Notice, SegmentLook, SourceView, TestRead } from '@/lib/engine/types'
import { afterWords, cellWords, changeWords, holdsWords, lookWords, matching, noticeWords, readFrom, readSummary, readWords, seenWords } from './words'

const NOW = Date.parse('2026-12-28T10:48:08+05:30')
const at = (time: string) => `2026-12-28T${time}+05:30`

describe('how long ago the files were read', () => {
  const source = (last_read_at: string | null, light: 'ok' | 'bad' = 'ok', is_on = true) => ({ is_on, last_read_at, mark: { light, words: '' } })
  it('counts seconds, then shows the clock', () => {
    expect(readWords(source(at('10:48:08')), NOW)).toBe('Read 1 second ago')
    expect(readWords(source(at('10:48:03')), NOW)).toBe('Read 5 seconds ago')
    expect(readWords(source(at('10:46:00')), NOW)).toBe('Last read 10:46:00')
  })
  it('shows the clock at once when the folder is lost, and says when nothing is read', () => {
    expect(readWords(source(at('10:48:07'), 'bad'), NOW)).toBe('Last read 10:48:07')
    expect(readWords(source(null), NOW)).toBe('Not read yet')
    expect(readWords(source(at('10:48:07'), 'ok', false), NOW)).toBe('Not read while switched off')
  })
})

it('writes how long after a trade it was read', () => {
  expect([0, 12, 599, 600, 36_000 + 1_200].map(afterWords)).toEqual(['0.0 s', '1.2 s', '59.9 s', '1 min', '1 h 2 min'])
})

describe('notices', () => {
  it('names the PC of a folder on the network, and the drive of any other', () => {
    const lost = (folder: string): Notice => ({ about: 'folder_lost', kind: 'xts', folder, since: at('10:48:07'), problem: '' })
    expect(noticeWords(lost('\\\\DEALER-PC\\XTS\\Trades'))).toMatchObject({
      tone: 'bad',
      title: 'The XTS folder cannot be reached since 10:48:07 IST',
      text: expect.stringMatching(/^Is DEALER-PC on and connected\?/),
    })
    expect(noticeWords(lost('D:\\Trades')).text).toMatch(/^Is its drive connected\?/)
  })
  it('counts one and many', () => {
    expect(noticeWords({ about: 'lines_not_read', count: 1 })).toMatchObject({ title: '1 new line could not be read', text: expect.stringMatching(/^It may be a trade of/) })
    expect(noticeWords({ about: 'lines_not_read', count: 2 }).title).toBe('2 new lines could not be read')
    expect(noticeWords({ about: 'no_file', kind: 'gets', segments: ['NSE F&O', 'BSE F&O', 'NSE cash'] }).title).toBe(
      'No GETS file yet today for NSE F&O, BSE F&O and NSE cash',
    )
  })
})

const look = (over: Partial<SegmentLook>): SegmentLook => ({
  segment: 'nse_fo',
  name: 'NSE F&O',
  has_sample: true,
  day: '2026-12-28',
  is_today: true,
  problem: null,
  columns: 27,
  layout: 0,
  layouts: [],
  values: [],
  cells: [],
  ...over,
})

it('says what a folder holds for a segment', () => {
  const words = (over: Partial<SegmentLook>) => lookWords(look(over), '2026-12-28')
  expect(words({})).toBe('Today’s file found, 27 columns')
  expect(words({ day: '2026-12-24', is_today: false })).toBe('File of Thu 24 Dec found, 27 columns')
  expect(words({ columns: 0 })).toBe('Today’s file found, still empty')
  expect(words({ day: null })).toBe('No file of the last days found')
  expect(words({ has_sample: false })).toBe('Not yet: a sample file is needed')
  expect(lookWords(undefined, '2026-12-28')).toBe('Choose the folder first')
})

it('explains the codes that stand in a file, and only those', () => {
  expect(cellWords('xts', 'state', '11')).toBe('11 = traded')
  expect(cellWords('xts', 'state', '7')).toBe('7 = not a normal trade')
  expect(cellWords('gets', 'side', '2')).toBe('2 = sell')
  expect(cellWords('gets', 'quantity', '2')).toBe('2')
  expect(cellWords('gets', 'quantity', undefined)).toBe('No such column')
})

describe('a test read', () => {
  const read = (over: Partial<TestRead['segments'][number]>, can_save = true): TestRead => ({
    kind: 'xts',
    account: 'TESTM1',
    at: at('10:48:08'),
    segments: [{ segment: 'nse_fo', name: 'NSE F&O', day: '2026-12-28', problem: null, lines: 2404, trades: 182, other_lines: 2219, not_read: 3, first: null, last: null, ...over }],
    positions: [],
    not_read: [],
    can_save,
  })
  it('says what was read', () => {
    expect(readSummary(read({}))).toEqual({ tone: 'ok', title: 'The files can be read', text: '2,404 lines: 182 trades of TESTM1, 2,219 of other accounts, 3 not read' })
    expect(readFrom(read({}))).toBe('Read at 10:48:08 IST from today’s files.')
    expect(readFrom(read({ day: '2026-12-24' }))).toMatch(/from the newest file of each segment/)
  })
  it('warns when no line is of the account, and refuses when no line can be read', () => {
    expect(readSummary(read({ trades: 0 }))).toMatchObject({ tone: 'warning', title: 'The files can be read, but no line is of TESTM1' })
    expect(readSummary(read({ trades: 0, other_lines: 0 }, false))).toMatchObject({ tone: 'bad', title: 'No line could be read' })
  })
})

describe('changing the master', () => {
  const source = (kind: 'xts' | 'gets', account: string, is_on = true) => ({ kind, account, is_on }) as SourceView
  const both = [source('xts', 'TESTM1'), source('gets', 'TM01')]
  it('says which files are switched off by an empty code', () => {
    const { lines, button } = changeWords(both, { xts: 'TESTM2' })
    expect(button).toBe('Change master to TESTM2')
    expect(lines).toContain('GETS files are switched off.')
    expect(lines).toContain('The trades of TESTM1 and TM01 stay in the records.')
  })
  it('has nothing to say until a code is typed', () => {
    expect(changeWords(both, { xts: ' ' })).toEqual({ lines: [], button: 'Change master' })
  })
})

it('names the position only when one contract differs', () => {
  const one = { before: 130, now: -65 }
  expect(holdsWords([one], 'now')).toBe('The master holds −65')
  expect(holdsWords([one, one], 'before')).toBe('The master holds what was counted before')
})

it('says who saw a line, with the day when it was not today', () => {
  expect(seenWords('Vikram Shah', at('09:51:00'), '2026-12-28')).toBe('Seen by Vikram Shah, 09:51')
  expect(seenWords('Vikram Shah', at('09:51:00'), '2026-12-29')).toBe('Seen by Vikram Shah, Mon 28 Dec 09:51')
})

it('finds rows that hold every typed word', () => {
  const rows = ['NIFTY 29 Dec 2026 26000 CE', 'NIFTY 29 Dec 2026 25900 PE', 'RELIANCE']
  expect(matching(rows, 'nifty pe', (r) => r)).toEqual([rows[1]])
  expect(matching(rows, '  ', (r) => r)).toEqual(rows)
})
