// The words of the two tabs that are worked out from a row or a filter.
import type { Tone } from '@/components/app/badges'
import type { SortState } from '@/components/app/table'
import type { ActionsSort, LogLine, WhoFilter } from '@/lib/engine/types'
import type { ProblemRow } from '@/lib/engine/mirroring'
import { count, fmtWhen } from '@/lib/format'

const EVERYONE = 'everyone'
const SYSTEM = 'system'
const PERSON = 'person:'

/** The person filter as one text for a list, and back. */
export const whoValue = (who: WhoFilter | null): string =>
  who === null ? EVERYONE : who.kind === 'system' ? SYSTEM : PERSON + who.user_id

export function whoFilter(value: string): WhoFilter | null {
  if (value === EVERYONE) return null
  return value === SYSTEM ? { kind: 'system' } : { kind: 'person', user_id: value.slice(PERSON.length) }
}

const ORDER: Record<ActionsSort, [ascending: string, descending: string]> = {
  time: ['oldest first', 'newest first'],
  who: ['by person, A to Z', 'by person, Z to A'],
  action: ['by action, A to Z', 'by action, Z to A'],
  result: ['refused first', 'done first'],
}

export const totalWords = (total: number, sort: SortState<ActionsSort>): string =>
  `${count(total, 'action')}, ${ORDER[sort.by][sort.ascending ? 0 : 1]}`

const LEVELS: Record<string, { words: string; tone: Tone | null }> = {
  ERROR: { words: 'Error', tone: 'bad' },
  WARN: { words: 'Warning', tone: 'warning' },
  INFO: { words: 'Info', tone: null },
  DEBUG: { words: 'Detail', tone: null },
  TRACE: { words: 'Fine detail', tone: null },
}

export const levelWords = (level: string | null) => LEVELS[level ?? ''] ?? { words: level ?? 'Not known', tone: null }

/** On every line, or shown elsewhere on it. */
const LEFT_OUT = new Set(['ts', 'level', 'service', 'version', 'environment', 'mode', 'trace_id', 'event', 'message', 'target'])

/** `user vikram`; a time gets its unit after the figure: `locked_secs: 300` is `locked 300 s`. */
function fieldWords({ name, value }: LogLine['fields'][number]): string {
  const plain = value.replace(/^"(.*)"$/s, '$1')
  const timed = /^(.+)_(secs|ms)$/.exec(name)
  if (timed) return `${timed[1]!.replaceAll('_', ' ')} ${plain} ${timed[2] === 'secs' ? 's' : 'ms'}`
  return `${name.replaceAll('_', ' ')} ${plain}`
}

/** The second line of a message: `login.refused · user vikram · attempt 5 · locked 300 s`. */
export function detailWords(line: LogLine): string {
  const fields = line.fields.filter((f) => !LEFT_OUT.has(f.name)).map(fieldWords)
  return [line.event, ...fields].filter(Boolean).join(' · ')
}

export const openWords = (open: number): string =>
  open === 0 ? 'None is open. Every problem stays in this list.' : `${open} ${open === 1 ? 'is' : 'are'} open. Nothing disappears by itself except what solves itself.`

/** `Vikram Shah, 10:02:11 IST`, or that it was solved without a person. */
export const doneWords = ({ done_at: at, done_by: by }: ProblemRow, today: string): string => `${by ?? 'By itself'}, ${fmtWhen(at!, today)}`
