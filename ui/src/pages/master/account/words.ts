// The sentences about a master that is one XTS account.
import type { AccountDraft, AccountNotice, AccountRead, AccountSource, FilesCompared, PositionAnswer, PositionQuestion, SegmentCompared } from '@/lib/engine/account-source'
import type { MasterView } from '@/lib/engine/types'
import { count, fmtClock, fmtDay, fmtWhen, price, signed, toMs } from '@/lib/format'
import type { NoticeWords } from '../words'

const n = (value: number) => value.toLocaleString('en-IN')
const listed = (words: string[]): string => (words.length < 2 ? words.join('') : `${words.slice(0, -1).join(', ')} and ${words.at(-1)}`)

const NOT_KNOWN = 'Newer trades of the master are not known.'

/** Another log in, account or choice of segments must be test read before it is saved. */
export const draftKey = (draft: AccountDraft): string => JSON.stringify([draft.log_in_id, draft.account.trim().toUpperCase(), [...draft.segments].sort()])

/** "Read 1 second ago"; the clock once it is longer ago than a person would count. */
export function readWords({ last_read_at, mark }: Pick<AccountSource, 'last_read_at' | 'mark'>, now: number, today: string): string {
  if (!last_read_at) return 'Not read yet'
  const seconds = Math.floor((now - toMs(last_read_at)) / 1000)
  if (mark.light === 'bad' || seconds >= 60) return `Last read ${fmtWhen(last_read_at, today)}`
  return `Read ${count(Math.max(1, seconds), 'second')} ago`
}

/** What is known about the positions from before today. */
export function comparedWords(account: Pick<AccountSource, 'questions' | 'is_compared' | 'compared_at' | 'comparison'>, today: string): string {
  if (!account.is_compared) return 'Earlier positions: not compared with the broker yet today'
  const open = account.questions.filter((asked) => asked.about !== 'missing').length
  const when = fmtWhen(account.compared_at, today)
  if (account.comparison === 'went_on') return `Earlier positions: the app’s count since ${when}, not compared with the broker`
  const at = `compared at ${when}`
  if (open === 0 && account.comparison === 'decided') return `Earlier positions: a person decided about the differences, ${at}`
  if (open === 0) return `Earlier positions: same as at the broker, ${at}`
  return `Earlier positions: ${n(open)} ${open === 1 ? 'is' : 'are'} different or not known, ${at}`
}

/** "Not counted in the broker’s list: 44 trades of other accounts". Null when everything counts. */
export function othersWords(account: Pick<AccountSource, 'other_accounts' | 'other_segments' | 'from_this_app'>): string | null {
  const parts = [
    account.other_accounts > 0 && `${count(account.other_accounts, 'trade')} of other accounts`,
    account.other_segments > 0 && `${n(account.other_segments)} in other segments`,
    account.from_this_app > 0 && `${n(account.from_this_app)} sent by this app`,
  ].filter((part) => part !== false)
  return parts.length > 0 ? `In the broker’s list, but not counted: ${listed(parts)}` : null
}

/** The app reads only the day itself from the broker, so a day it did not read to its end stays unknown. */
export const missedWords = (since: string): string => `The app did not read ${fmtDay(since)} to its end, so trades of the master may be missing since then.`

export function accountNoticeWords(notice: AccountNotice, log_in: string, today: string): NoticeWords {
  switch (notice.about) {
    case 'no_answer':
      return {
        tone: 'bad',
        title: `XTS has not answered since ${fmtWhen(notice.since, today)}`,
        text: `${NOT_KNOWN} The app tries again by itself. The next answer holds the whole day, so no trade is lost. ${notice.problem}`,
      }
    case 'logged_out':
      return loggedOutWords(notice, log_in, today)
    case 'no_contracts':
      return {
        tone: 'warning',
        title: `No contract list of today for ${listed(notice.segments)}`,
        text: `The broker names contracts by number only. ${notice.trades > 0 ? `${count(notice.trades, 'trade waits', 'trades wait')}` : 'New trades wait'} until the list is loaded.`,
      }
    case 'not_compared':
      return notice.is_not_readable
        ? {
            tone: 'warning',
            title: 'The broker’s list of positions could not be read',
            text: 'New trades wait for the comparison with the broker. Compare again, or go on with what the app counted.',
          }
        : {
            tone: 'warning',
            title: 'Earlier positions are not compared with the broker yet',
            text: 'New trades wait until the broker’s list of positions was read. The app keeps asking.',
          }
    case 'different': {
      const one = notice.count === 1
      const missed = notice.missed_since ? `${missedWords(notice.missed_since)} ` : ''
      return {
        tone: 'warning',
        title: `${count(notice.count, 'position')} of earlier days ${one ? 'is' : 'are'} different or not known`,
        text: `${missed}New trades in ${one ? 'it' : `these ${n(notice.count)}`} wait until you decide. All others go on.`,
      }
    }
    case 'missing':
      return {
        tone: 'warning',
        title: `XTS no longer lists ${count(notice.count, 'trade')} that ${notice.count === 1 ? 'was' : 'were'} counted`,
        text: `Missing since ${fmtWhen(notice.since, today)}. New trades in ${notice.count === 1 ? 'this contract' : 'these contracts'} wait until you decide.`,
      }
    case 'not_read':
      return {
        tone: 'warning',
        title: `${count(notice.count, 'new trade')} could not be read`,
        text: 'The positions of the master may be wrong. Look at each one, then mark it as seen.',
      }
  }
}

function loggedOutWords(notice: Extract<AccountNotice, { about: 'logged_out' }>, log_in: string, today: string): NoticeWords {
  const since = fmtWhen(notice.since, today)
  switch (notice.why) {
    case 'key_taken':
      return {
        tone: 'bad',
        title: `Another program logged in with the key of ${log_in} at ${since}`,
        text: `${NOT_KNOWN} The app does not log in again by itself, so that the two do not push each other out. Close the other program first.`,
      }
    case 'key_refused':
      return { tone: 'bad', title: `The broker refused the log in of ${log_in}`, text: `${NOT_KNOWN} ${notice.words ?? ''}`.trim() }
    default:
      return { tone: 'bad', title: `${log_in} is logged out since ${since}`, text: `${NOT_KNOWN} Log in to read on. The broker’s list holds the whole day.` }
  }
}

export type Summary = { tone: 'ok' | 'warning' | 'bad'; title: string; text: string }

export function accountSummary(read: AccountRead): Summary {
  const { account, trades, first, last, not_read } = read
  const times = first && last ? `, ${first} to ${last} IST` : ''
  const numbers = trades > 0 ? `${count(trades, 'trade')} of ${account} today${times}` : `No trade of ${account} yet today`
  if (not_read > 0) {
    return {
      tone: 'warning',
      title: `${count(not_read, 'row')} of the broker’s lists could not be read`,
      text: `${numbers}. Look at the rows not read before you save.`,
    }
  }
  return { tone: 'ok', title: 'The account can be read', text: trades > 0 ? `${numbers}. All could be read.` : `${numbers}.` }
}

/** The files are the better source when they hold the account's trades. */
export function inFilesWords(masters: string[], account: string): string | null {
  if (masters.length === 0) return null
  return `Today’s trade files of ${listed(masters)} have trades of ${account} too. The files are the better source: they are read without a log in, and they hold the trades of every account. Add ${account} as an account of the files instead, if you can.`
}

/** What a person sees of a question. While this stays the same, their choice still fits, also when it was asked anew. */
export const questionKey = ({ about, contract, product, app, broker, trade }: PositionQuestion): string =>
  JSON.stringify(about === 'missing' ? [about, contract, product, trade?.number] : [about, contract, product, app, broker])

type Asked = Pick<PositionQuestion, 'about' | 'app' | 'broker' | 'trade'>

/** What a person can choose for one contract; the usual answer comes first. */
export function answersOf({ about, app, broker }: Asked): { value: PositionAnswer; words: string }[] {
  if (about === 'missing') {
    return [
      { value: 'broker', words: `Taken back: ${signed(broker ?? 0)}` },
      { value: 'app', words: `Still counts: ${signed(app)}` },
    ]
  }
  const its = { value: 'app' as const, words: `The app’s ${signed(app)}` }
  if (broker === null) return [its, { value: 'broker', words: 'Count from 0' }]
  return [{ value: 'broker', words: `The broker’s ${signed(broker)}` }, its]
}

/** "Bought 65 at 41.15, 10:47:12 IST, trade number 91207110" */
export function tradeWords({ trade }: Asked): string {
  if (!trade) return ''
  return `${trade.is_buy ? 'Bought' : 'Sold'} ${n(trade.units)} at ${price(trade.price)}, ${fmtClock(trade.at)}, trade number ${trade.number}`
}

export function filesSummary({ account, segments, not_read }: FilesCompared): Summary {
  // The lists of trades are cut at 2,000, the numbers of the segments are not.
  const readable = segments.filter((segment) => segment.problem === null)
  const sum = (of: (segment: SegmentCompared) => number) => readable.reduce((total, segment) => total + of(segment), 0)
  if (readable.length === 0) return { tone: 'bad', title: 'Nothing could be compared', text: 'No file of today could be read. Check the folder.' }
  const [same, onlyXts, onlyFiles, different] = [sum((s) => s.in_both), sum((s) => s.only_account), sum((s) => s.only_files), sum((s) => s.different)]
  const all = same + onlyXts + onlyFiles + different
  const left = [
    segments.length > readable.length && `${listed(segments.filter((s) => s.problem !== null).map((s) => s.name))} could not be compared.`,
    not_read > 0 && `${count(not_read, 'row')} of XTS could not be read.`,
  ].filter((part) => part !== false)
  const summary = (tone: Summary['tone'], title: string, text: string): Summary => ({ tone, title, text: [text, ...left].join(' ') })
  if (all === 0) return summary('warning', `No trade of ${account} yet today`, 'There is none in the files and none at XTS.')
  if (all === same) {
    const title = same === 1 ? 'The only trade is the same in both' : `All ${n(same)} trades are the same in both`
    return summary(not_read > 0 ? 'warning' : 'ok', title, 'The files and XTS give the same trades.')
  }
  const others = [onlyXts > 0 && `${n(onlyXts)} only at XTS`, onlyFiles > 0 && `${n(onlyFiles)} only in the files`, different > 0 && `${n(different)} with other numbers`]
  return summary('warning', `${n(same)} of ${count(all, 'trade')} ${same === 1 ? 'is' : 'are'} the same in both`, `The others: ${listed(others.filter((part) => part !== false))}.`)
}

/** The folder of the XTS files that another master reads, for the first look. */
export function knownFolder(masters: MasterView[]): string {
  return masters.flatMap((master) => master.sources).find((source) => source.kind === 'xts')?.folder ?? ''
}
