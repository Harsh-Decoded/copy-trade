// What a person ticks for an Excel file, and what the window says about it.
import type { DownloadDraft, DownloadLook } from '@/lib/engine/reports'
import { count } from '@/lib/format'

export type Sheet = 'orders' | 'trades' | 'positions' | 'actions'

export const SHEETS: { value: Sheet; words: string }[] = [
  { value: 'orders', words: 'Orders' },
  { value: 'trades', words: 'Master trades, and what happened to each' },
  { value: 'positions', words: 'Positions of now' },
  { value: 'actions', words: 'Actions' },
]

/** What the window begins with. */
export const firstDraft = (ticked: Sheet[], day: string): DownloadDraft => ({
  orders: ticked.includes('orders'),
  trades: ticked.includes('trades'),
  positions: ticked.includes('positions'),
  actions: ticked.includes('actions'),
  from: day,
  to: day,
  mode: 'test',
})

/** A day that is half typed is an empty text, which the engine cannot read. */
export function missingDays({ from, to }: DownloadDraft): Record<string, string> {
  return { ...(!from && { from: 'Choose a day.' }), ...(!to && { to: 'Choose a day.' }) }
}

/** `5 trading days, 1,204 rows`. */
export function lookWords(look: DownloadLook | undefined): string {
  if (!look) return 'Counting the rows'
  if (Object.keys(look.wrong).length > 0) return 'Nothing to save yet'
  return `${count(look.trading_days, 'trading day')}, ${count(look.rows, 'row')}`
}
