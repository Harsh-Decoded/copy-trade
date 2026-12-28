// The sentences of the Instruments page.
import type { InstrumentsView } from '@/lib/engine/types'
import { count, fmtClock, fmtDay } from '@/lib/format'

export function aboutWords(view: InstrumentsView | undefined): string {
  if (!view) return 'Today’s contracts with their lot sizes.'
  if (!view.loaded_at) return `No list of ${fmtDay(view.day)} yet. It is loaded once a day from 08:30 IST, when Market Data is logged in.`
  return `${count(view.total, 'contract')} in the list of ${fmtDay(view.day)}, loaded at ${fmtClock(view.loaded_at)}.`
}

/** How many contracts are named; the rest is counted. */
const NAMED = 3

/** The master trades something that the list does not know. */
export function notListedWords(contracts: string[]): { title: string; text: string } | null {
  if (contracts.length === 0) return null
  const [be, lots, they] = contracts.length === 1 ? ['is', 'the lot size is', 'it'] : ['are', 'the lot sizes are', 'they']
  const more = contracts.length - NAMED
  const names = contracts.slice(0, NAMED).join(', ') + (more > 0 ? ` and ${more} more` : '')
  return {
    title: `${count(contracts.length, 'contract')} of the master ${be} not in today’s list`,
    text: `${names}: ${lots} not known, so ${they} would not be mirrored to any client.`,
  }
}

export const foundWords = (view: InstrumentsView): string =>
  view.rows.length < view.found ? `First ${view.rows.length} of ${view.found.toLocaleString('en-IN')}` : count(view.found, 'contract')
