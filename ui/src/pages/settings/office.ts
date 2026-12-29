// The sentences of the section Office PCs.
import type { ListedPc } from '@/lib/engine/office'
import { toMs } from '@/lib/format'

/** An office PC takes this port when none is typed. */
const USUAL_PORT = 47810

/** What to type on an office PC: the port only when it is not the usual one. */
export const addressesOf = (places: string[], port: number): string[] => (port === USUAL_PORT ? places : places.map((place) => `${place}:${port}`))

export const stateOf = (pc: Pick<ListedPc, 'is_connected'>): string => (pc.is_connected ? 'Connected' : 'Not connected')

/** `Good for 9:41 minutes`; null when the time is over. */
export function codeWords(until: string, now: number): string | null {
  const seconds = Math.ceil((toMs(until) - now) / 1000)
  if (seconds <= 0) return null
  return `Good for ${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, '0')} minutes`
}
