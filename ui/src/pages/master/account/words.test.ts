import { describe, expect, it } from 'vitest'
import type { AccountNotice, AccountRead, AccountSource, FilesCompared, PositionQuestion, SegmentCompared } from '@/lib/engine/account-source'
import type { MasterView } from '@/lib/engine/types'
import { accountNoticeWords, accountSummary, answersOf, comparedWords, draftKey, filesSummary, inFilesWords, knownFolder, othersWords, questionKey, readWords, tradeWords } from './words'

const TODAY = '2026-12-28'
const at = (time: string, day = TODAY) => `${day}T${time}+05:30`
const NOW = Date.parse(at('10:48:08'))

it('asks for a new test read when another account, log in or segment is chosen, not when spaces or small letters are typed', () => {
  const draft = { log_in_id: 1, account: 'TESTM1', segments: ['nse_fo' as const, 'bse_fo' as const], version: null }
  expect(draftKey({ ...draft, account: ' testm1 ', segments: ['bse_fo', 'nse_fo'], version: 3 })).toBe(draftKey(draft))
  for (const other of [{ account: 'TESTM2' }, { log_in_id: 2 }, { segments: ['nse_fo' as const] }]) {
    expect(draftKey({ ...draft, ...other })).not.toBe(draftKey(draft))
  }
})

it('counts seconds since the last answer, then shows the clock', () => {
  const account = (last_read_at: string | null, light: 'ok' | 'bad' = 'ok') => ({ last_read_at, mark: { light, words: '' } })
  expect(readWords(account(at('10:48:07')), NOW, TODAY)).toBe('Read 1 second ago')
  expect(readWords(account(at('10:48:07'), 'bad'), NOW, TODAY)).toBe('Last read 10:48:07 IST')
  expect(readWords(account(at('16:00:02', '2026-12-24')), NOW, TODAY)).toMatch(/^Last read .*24.* IST$/)
  expect(readWords(account(null), NOW, TODAY)).toBe('Not read yet')
})

const question = (over: Partial<PositionQuestion>): PositionQuestion => ({
  id: 1,
  about: 'earlier',
  contract: 'NIFTY 29 Dec 2026 25900 PE',
  segment: 'NSE F&O',
  product: 'nrml',
  app: -1300,
  broker: -650,
  trade: null,
  asked_at: at('08:31:10'),
  ...over,
})
const shares = question({ id: 2, about: 'shares', app: 250, broker: null })
const missing = question({
  id: 3,
  about: 'missing',
  app: 0,
  broker: -65,
  trade: { at: at('10:47:12'), is_buy: true, units: 65, price: '41.15', number: '91207110' },
})

describe('earlier positions', () => {
  const account = (questions: PositionQuestion[], is_compared = true, comparison: AccountSource['comparison'] = 'same') => ({
    questions,
    is_compared,
    comparison,
    compared_at: at('08:31:10'),
  })
  it('are the same, different, or not compared yet', () => {
    expect(comparedWords(account([]), TODAY)).toBe('Earlier positions: same as at the broker, compared at 08:31:10 IST')
    expect(comparedWords(account([question({}), shares, missing]), TODAY)).toBe('Earlier positions: 2 are different or not known, compared at 08:31:10 IST')
    expect(comparedWords(account([], false), TODAY)).toBe('Earlier positions: not compared with the broker yet today')
  })
  it('are never called the same when nobody compared them or the app’s count was kept', () => {
    expect(comparedWords(account([], true, 'went_on'), TODAY)).toBe('Earlier positions: the app’s count since 08:31:10 IST, not compared with the broker')
    expect(comparedWords(account([], true, 'decided'), TODAY)).toBe('Earlier positions: a person decided about the differences, compared at 08:31:10 IST')
  })
  it('offer the broker’s number first, and the app’s for shares that the broker never names', () => {
    expect(answersOf(question({}))).toEqual([
      { value: 'broker', words: 'The broker’s −650' },
      { value: 'app', words: 'The app’s −1,300' },
    ])
    expect(answersOf(shares)).toEqual([
      { value: 'app', words: 'The app’s +250' },
      { value: 'broker', words: 'Count from 0' },
    ])
  })
})

it('a missing trade is taken back or still counts', () => {
  expect(answersOf(missing)).toEqual([
    { value: 'broker', words: 'Taken back: −65' },
    { value: 'app', words: 'Still counts: 0' },
  ])
  expect(tradeWords(missing)).toBe('Bought 65 at 41.15, 10:47:12 IST, trade number 91207110')
})

it('a choice is kept while a question shows the same, not when its numbers change', () => {
  expect(questionKey(question({ id: 9, asked_at: at('08:40:00') }))).toBe(questionKey(question({})))
  for (const other of [{ app: -650 }, { broker: 0 }, { product: 'mis' as const }, { about: 'shares' as const }]) {
    expect(questionKey(question(other))).not.toBe(questionKey(question({})))
  }
  expect(questionKey({ ...missing, app: 65, broker: 0 }), 'newer trades change the position, not the missing trade').toBe(questionKey(missing))
})

it('names what of the broker’s list is not counted', () => {
  expect(othersWords({ other_accounts: 0, other_segments: 0, from_this_app: 0 })).toBeNull()
  expect(othersWords({ other_accounts: 44, other_segments: 3, from_this_app: 1 })).toBe(
    'In the broker’s list, but not counted: 44 trades of other accounts, 3 in other segments and 1 sent by this app',
  )
})

describe('notices', () => {
  const words = (notice: AccountNotice) => accountNoticeWords(notice, 'Office dealer', TODAY)
  it('say that nothing is lost while the broker does not answer', () => {
    const silent = words({ about: 'no_answer', since: at('10:48:07'), problem: 'The server has not answered yet.' })
    expect(silent).toMatchObject({ tone: 'bad', title: 'XTS has not answered since 10:48:07 IST' })
    expect(silent.text).toContain('no trade is lost. The server has not answered yet.')
  })
  it('say why the log in stays out', () => {
    const out = (why: 'key_taken' | 'key_refused' | 'logged_out') => words({ about: 'logged_out', why, since: at('10:48:07'), words: 'Invalid key.' })
    expect(out('key_taken').title).toBe('Another program logged in with the key of Office dealer at 10:48:07 IST')
    expect(out('key_refused')).toMatchObject({ title: 'The broker refused the log in of Office dealer', text: 'Newer trades of the master are not known. Invalid key.' })
    expect(out('logged_out').title).toBe('Office dealer is logged out since 10:48:07 IST')
  })
  it('name the missed day, and count in words', () => {
    expect(words({ about: 'different', count: 3, missed_since: '2026-12-24' })).toMatchObject({
      title: '3 positions of earlier days are different or not known',
      text: 'The app did not read 24 Dec 2026 to its end, so trades of the master may be missing since then. New trades in these 3 wait until you decide. All others go on.',
    })
    expect(words({ about: 'different', count: 1, missed_since: null })).toMatchObject({
      title: '1 position of earlier days is different or not known',
      text: 'New trades in it wait until you decide. All others go on.',
    })
    expect(words({ about: 'missing', count: 1, since: at('10:47:50') })).toMatchObject({
      title: 'XTS no longer lists 1 trade that was counted',
      text: 'Missing since 10:47:50 IST. New trades in this contract wait until you decide.',
    })
    expect(words({ about: 'no_contracts', segments: ['NSE F&O', 'BSE F&O'], trades: 1 }).text).toContain('1 trade waits until')
  })
})

describe('a test read', () => {
  const read = (over: Partial<AccountRead>): AccountRead => ({
    account: 'TESTM1',
    log_in: 'Office dealer',
    at: at('10:48:08'),
    trades: 222,
    first: '09:15:03',
    last: '10:48:06',
    not_read: 0,
    lines: [],
    positions: [],
    rows: [],
    other_segments: 0,
    in_files_of: [],
    ...over,
  })
  it('says how many trades were read, or that some were not', () => {
    expect(accountSummary(read({}))).toEqual({
      tone: 'ok',
      title: 'The account can be read',
      text: '222 trades of TESTM1 today, 09:15:03 to 10:48:06 IST. All could be read.',
    })
    expect(accountSummary(read({ trades: 0, first: null, last: null })).text).toBe('No trade of TESTM1 yet today.')
    expect(accountSummary(read({ not_read: 2 }))).toMatchObject({ tone: 'warning', title: '2 rows of the broker’s lists could not be read' })
  })
  it('advises the files when they hold the account’s trades', () => {
    expect(inFilesWords([], 'TESTM1')).toBeNull()
    expect(inFilesWords(['Dealer'], 'TESTM1')).toContain('Today’s trade files of Dealer have trades of TESTM1 too. The files are the better source')
  })
})

describe('the same day from XTS and from the files', () => {
  const segment = (over: Partial<SegmentCompared>): SegmentCompared => ({
    segment: 'nse_fo',
    name: 'NSE F&O',
    problem: null,
    in_files: 0,
    at_broker: 0,
    in_both: 0,
    only_files: 0,
    only_account: 0,
    different: 0,
    ...over,
  })
  const compared = (segments: SegmentCompared[], not_read = 0): FilesCompared => ({
    account: 'TESTM1',
    at: at('10:48:08'),
    day: TODAY,
    segments,
    in_both: 0,
    only_files: [],
    only_account: [],
    different: [],
    not_read,
  })
  it('is the same, or names what differs', () => {
    expect(filesSummary(compared([segment({ in_both: 218 })]))).toMatchObject({ tone: 'ok', title: 'All 218 trades are the same in both' })
    expect(filesSummary(compared([segment({ in_both: 216, only_account: 1, different: 1 })]))).toMatchObject({
      tone: 'warning',
      title: '216 of 218 trades are the same in both',
      text: 'The others: 1 only at XTS and 1 with other numbers.',
    })
  })
  it('names a segment without a file, and never calls that a proof', () => {
    const bse = segment({ segment: 'bse_cash', name: 'BSE cash', problem: 'The app knows no sample of this file yet.', at_broker: 4 })
    expect(filesSummary(compared([segment({ in_both: 1 }), bse]))).toMatchObject({
      title: 'The only trade is the same in both',
      text: 'The files and XTS give the same trades. BSE cash could not be compared.',
    })
    expect(filesSummary(compared([bse]))).toMatchObject({ tone: 'bad', title: 'Nothing could be compared' })
    expect(filesSummary(compared([segment({ in_both: 1 })], 2))).toMatchObject({ tone: 'warning', text: 'The files and XTS give the same trades. 2 rows of XTS could not be read.' })
    expect(filesSummary(compared([segment({})])).title).toBe('No trade of TESTM1 yet today')
  })
  it('starts with the folder that another master reads', () => {
    const master = (kind: 'xts' | 'gets', folder: string) => ({ sources: [{ kind, folder }] }) as unknown as MasterView
    expect(knownFolder([master('gets', 'G:\\'), master('xts', 'X:\\')])).toBe('X:\\')
    expect(knownFolder([])).toBe('')
  })
})
