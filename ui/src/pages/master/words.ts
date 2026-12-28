// The sentences of the Master source page.
import type { FileKind, MasterChange, MasterView, Notice, SegmentLook, SourceView, TestRead } from '@/lib/engine/types'
import { count, fmtClock, fmtHm, fmtShortDay, fmtTime, istDay, signed, toMs } from '@/lib/format'

export const KINDS: FileKind[] = ['xts', 'gets']

export const kindWords = (kind: FileKind): string => (kind === 'xts' ? 'XTS' : 'GETS')
export const fromWords = (from: FileKind[]): string => from.map(kindWords).join(', ')

const list = (words: string[]): string =>
  words.length < 2 ? words.join('') : `${words.slice(0, -1).join(', ')} and ${words.at(-1)}`

/** "Read 1 second ago"; the clock once it is longer ago than a person would count. */
export function readWords(source: Pick<SourceView, 'is_on' | 'last_read_at' | 'mark'>, now: number): string {
  if (!source.is_on) return 'Not read while switched off'
  if (!source.last_read_at) return 'Not read yet'
  const seconds = Math.floor((now - toMs(source.last_read_at)) / 1000)
  if (source.mark.light === 'bad' || seconds >= 60) return `Last read ${fmtTime(source.last_read_at)}`
  return `Read ${count(Math.max(1, seconds), 'second')} ago`
}

/** `1.2 s`, `4 min`: how long after a trade the app read it. */
export function afterWords(tenths: number): string {
  if (tenths < 600) return `${(tenths / 10).toFixed(1)} s`
  const minutes = Math.floor(tenths / 600)
  return minutes < 60 ? `${minutes} min` : `${Math.floor(minutes / 60)} h ${minutes % 60} min`
}

/** `\\DEALER-PC\XTS\Trades` is on the PC DEALER-PC. */
const pcOf = (folder: string): string | null => /^[\\/]{2}([^\\/]+)/.exec(folder)?.[1] ?? null

export type NoticeWords = { tone: 'warning' | 'bad'; title: string; text: string }

export function noticeWords(notice: Notice): NoticeWords {
  switch (notice.about) {
    case 'folder_lost': {
      const pc = pcOf(notice.folder)
      return {
        tone: 'bad',
        title: `The ${kindWords(notice.kind)} folder cannot be reached since ${fmtClock(notice.since)}`,
        text: `${pc ? `Is ${pc} on and connected?` : 'Is its drive connected?'} Newer trades of the master are not known. The app keeps trying and then reads everything it missed.`,
      }
    }
    case 'cannot_open':
      return {
        tone: 'bad',
        title: `The ${kindWords(notice.kind)} file of ${notice.segment} cannot be opened`,
        text: `Newer trades of the master in it are not known. The app keeps trying. Windows says: ${notice.problem}`,
      }
    case 'written_again': {
      const n = notice.differences.length
      return {
        tone: 'warning',
        title: `${kindWords(notice.kind)} wrote the ${notice.name} file again at ${fmtClock(notice.since)}`,
        text: `${n === 1 ? 'One position is' : `${n} positions are`} different in the new file. That file waits until you decide.`,
      }
    }
    case 'lines_not_read':
      return {
        tone: 'warning',
        title: `${count(notice.count, 'new line')} could not be read`,
        text: `${notice.count === 1 ? 'It may be a trade' : 'They may be trades'} of the master, so its positions may be wrong. Look at each line, then mark it as seen.`,
      }
    case 'no_file':
      return {
        tone: 'warning',
        title: `No ${kindWords(notice.kind)} file yet today for ${list(notice.segments)}`,
        text: 'The exchanges trade today. Is the dealer software running and writing its trade files?',
      }
    case 'no_holidays':
      return {
        tone: 'warning',
        title: `The app has no holiday list for ${notice.year}`,
        text: 'It takes every weekday as a trading day until an update brings the list.',
      }
  }
}

/** What a segment's tick box says about the folder. */
export function lookWords(look: SegmentLook | undefined, today: string): string {
  if (!look) return 'Choose the folder first'
  if (!look.has_sample) return 'Not yet: a sample file is needed'
  if (look.problem) return look.problem
  if (!look.day) return 'No file of the last days found'
  const file = look.is_today ? 'Today’s file found' : `File of ${fmtShortDay(look.day, today)} found`
  return look.columns > 0 ? `${file}, ${count(look.columns, 'column')}` : `${file}, still empty`
}

/** What stands in a column of the last line, with the meaning of the codes that the app reads. */
export function cellWords(kind: FileKind, value: string, cell: string | undefined): string {
  if (cell === undefined) return 'No such column'
  if (cell === '') return 'Empty'
  if (value === 'state' && kind === 'xts') return cell === '11' ? '11 = traded' : `${cell} = not a normal trade`
  if (value === 'side' && cell === '1') return '1 = buy'
  if (value === 'side' && cell === '2') return '2 = sell'
  return cell
}

export type ReadSummary = { tone: 'ok' | 'warning' | 'bad'; title: string; text: string }

export function readSummary(read: TestRead): ReadSummary {
  const sum = (of: (segment: TestRead['segments'][number]) => number) => read.segments.reduce((total, s) => total + of(s), 0)
  const n = (value: number) => value.toLocaleString('en-IN')
  const [lines, trades] = [sum((s) => s.lines), sum((s) => s.trades)]
  const numbers = `${count(lines, 'line')}: ${count(trades, 'trade')} of ${read.account}, ${n(sum((s) => s.other_lines))} of other accounts, ${n(sum((s) => s.not_read))} not read`
  if (!read.can_save) {
    const text = lines === 0 ? 'There is no line in the files. Check the folder and the segments.' : `${numbers}. Check the columns.`
    return { tone: 'bad', title: 'No line could be read', text }
  }
  if (trades === 0) {
    return { tone: 'warning', title: `The files can be read, but no line is of ${read.account}`, text: `${numbers}. Is the account code right?` }
  }
  return { tone: 'ok', title: 'The files can be read', text: numbers }
}

/** "Read at 10:48:08 IST from today’s files." */
export function readFrom(read: TestRead): string {
  const today = istDay(read.at)
  const isToday = read.segments.every((s) => s.day === null || s.day === today)
  return `Read at ${fmtClock(read.at)} from ${isToday ? 'today’s files' : 'the newest file of each segment'}.`
}

/** What the change does, line by line, and the words on its button. */
export function changeWords(sources: SourceView[], accounts: MasterChange['accounts']): { lines: string[]; button: string } {
  const typed = sources.map((source) => ({ source, code: accounts[source.kind]?.trim() ?? '' }))
  const named = [...new Set(typed.filter((t) => t.code).map((t) => t.code))]
  const gone = [...new Set(typed.filter((t) => t.code !== t.source.account).map((t) => t.source.account))]
  const off = typed.filter((t) => !t.code && t.source.is_on).map((t) => kindWords(t.source.kind))
  if (named.length === 0) return { lines: [], button: 'Change master' }
  return {
    lines: [
      `The positions on this page are counted again for ${list(named)}.`,
      ...(gone.length > 0 ? [`The trades of ${list(gone)} stay in the records.`] : []),
      ...(off.length > 0 ? [`${list(off)} files are switched off.`] : []),
      'Folders and columns stay as they are.',
    ],
    button: `Change master to ${named.join(', ')}`,
  }
}

/** "The master holds +65." for the one contract that differs. */
export function holdsWords(differences: { before: number; now: number }[], which: 'before' | 'now'): string {
  const [only] = differences
  if (differences.length === 1 && only) return `The master holds ${signed(only[which])}`
  return which === 'now' ? 'The master holds what the new file says' : 'The master holds what was counted before'
}

export function seenWords(by: string | null, at: string, today: string): string {
  const day = istDay(at)
  return `Seen by ${by ?? 'someone'}, ${day === today ? '' : `${fmtShortDay(day, today)} `}${fmtHm(at)}`
}

/** Keeps the rows whose words hold every word that was typed: "nifty ce". */
export function matching<Row>(rows: Row[], search: string, words: (row: Row) => string): Row[] {
  const wanted = search.toLowerCase().split(/\s+/).filter(Boolean)
  if (wanted.length === 0) return rows
  return rows.filter((row) => {
    const text = words(row).toLowerCase()
    return wanted.every((word) => text.includes(word))
  })
}

export const sourceOf = (master: MasterView, kind: FileKind): SourceView | undefined => master.sources.find((s) => s.kind === kind)
