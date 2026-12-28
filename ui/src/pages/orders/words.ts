// The Orders page in words: the line under the title, and the small line under a result.
import { seconds } from '@/components/run/words'
import type { DayCounts, Mode, ResultLine } from '@/lib/engine/mirroring'
import { count } from '@/lib/format'

/** `8 master trades. 23 pretend orders, all filled; 2 entries missed, 4 exits left open.` */
export function dayWords({ steps, orders, filled, missed, left_open: leftOpen }: DayCounts, mode: Mode): string {
  if (steps === 0) return 'No trade of a master on this day.'
  const sent = orders === 0 ? 'No orders' : `${count(orders, mode === 'test' ? 'pretend order' : 'order')}, ${filled === orders ? 'all' : filled} filled`
  const gaps = [missed > 0 && `${count(missed, 'entry', 'entries')} missed`, leftOpen > 0 && `${count(leftOpen, 'exit')} left open`].filter(Boolean)
  return `${count(steps, 'master trade')}. ${sent}${gaps.length > 0 ? `; ${gaps.join(', ')}` : ''}.`
}

/** The small line under a client's result: why, or how fast. */
export function underResult({ words, filled_after_ms: after }: ResultLine): string {
  if (words) return words
  return after === null ? '' : `${seconds(after)} after reading`
}
