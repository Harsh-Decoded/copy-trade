// The sentences of the client list from Excel: what the rows would do, and whether they can be saved.
import type { ClientListCheck, ClientRowKind } from '@/lib/engine/types'
import { count } from '@/lib/format'

const KINDS: { kind: ClientRowKind; words: string }[] = [
  { kind: 'new', words: 'new' },
  { kind: 'changed', words: 'changed' },
  { kind: 'same', words: 'the same' },
  { kind: 'fault', words: 'with a fault' },
]

const howMany = (check: ClientListCheck, kind: ClientRowKind) => check.rows.filter((row) => row.kind === kind).length

/** `2 new, 2 changed, 2 the same`. */
const summary = (check: ClientListCheck): string =>
  KINDS.map(({ kind, words }) => [howMany(check, kind), words] as const)
    .filter(([rows]) => rows > 0)
    .map(([rows, words]) => `${rows} ${words}`)
    .join(', ')

function leftOut(names: string[]): string {
  if (names.length === 0) return ''
  return names.length === 1 ? `${names[0]} is not in the file and stays as it is. ` : `${names.length} clients are not in the file and stay as they are. `
}

export type CheckWords = {
  tone: 'ok' | 'warning' | 'bad'
  title: string
  text: string
  /** The clients that Save would add or change. */
  toSave: number
}

export function checkWords(check: ClientListCheck): CheckWords {
  const faults = howMany(check, 'fault')
  if (faults > 0) {
    return {
      tone: 'bad',
      title: `${count(faults, 'row has', 'rows have')} a fault, so nothing can be saved`,
      text: `Correct the cells in Excel, save the file there, and choose it again.${faults < check.rows.length ? ' The other rows are fine.' : ''}`,
      toSave: 0,
    }
  }
  const toSave = howMany(check, 'new') + howMany(check, 'changed')
  if (toSave === 0) return { tone: 'warning', title: 'This file changes nothing', text: `${leftOut(check.not_in_file)}On and off never come from a file.`, toSave }
  const confirmed = check.confirmed > 0 ? `The broker confirmed ${check.confirmed === 1 ? 'the new code' : `the ${check.confirmed} new codes`}. ` : ''
  return { tone: 'ok', title: summary(check), text: `${confirmed}${leftOut(check.not_in_file)}On and off never come from a file.`, toSave }
}
