// The Orders page in words: the line under the title, and the small line under a result.
import { seconds } from '@/components/run/words'
import type { DayCounts, OnItsWay, ResultLine } from '@/lib/engine/mirroring'
import type { Mode } from '@/lib/engine/types'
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

/** Why an order is sent. */
export const WHY: Record<OnItsWay['why'], string> = {
  mirror: 'Mirrors the master',
  correct: 'Corrects the position',
  close: 'Closed by hand',
  risk: 'Closed at a limit',
}

/** What is known of an order beside its state. */
export function underOrder({ units, filled, price_changes: changes, broker_id: number }: OnItsWay): string {
  const parts = [filled > 0 && `${filled.toLocaleString('en-IN')} of ${units.toLocaleString('en-IN')} filled`, changes > 0 && `price changed ${count(changes, 'time')}`, number && `number ${number} at the broker`]
  return parts.filter(Boolean).join(', ')
}

/** `Asha Mehta: buy 20 INFY` */
export const cancelWords = ({ client, is_buy: isBuy, units, contract }: OnItsWay): string => `${client}: ${isBuy ? 'buy' : 'sell'} ${units.toLocaleString('en-IN')} ${contract}`

/** The line under the title of the orders on their way. */
export function waitWords(orders: number, waiting: number): string {
  const wait = `${count(waiting, 'entry', 'entries')} ${waiting === 1 ? 'waits' : 'wait'} for room: only so many opening orders go out in a minute`
  if (orders === 0) return `${wait}.`
  return waiting === 0 ? `${count(orders, 'order')} not over yet.` : `${count(orders, 'order')} not over yet. ${wait}.`
}
