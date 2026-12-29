// The lines of the path of one trade in words.
import type { OrderLine, TradeLine } from '@/lib/engine/mirroring'
import { fmtClock, signed } from '@/lib/format'

export function shouldWords(held: number, target: number): string {
  if (held === target) return `Holds ${signed(held)}, as it should`
  return `Should hold ${signed(target)}, holds ${signed(held)}`
}

export function orderWords({ is_buy: isBuy, units, limit }: OrderLine, isTest: boolean): string {
  return `${isTest ? 'Pretend order' : 'Order'}: ${isBuy ? 'buy' : 'sell'} ${units.toLocaleString('en-IN')}, limit ${limit}`
}

export function fillWords({ state, filled, average, ended_at: endedAt, words }: OrderLine): string {
  const done = filled > 0 && average !== null ? `${state.words} ${filled.toLocaleString('en-IN')} at ${average}` : state.words
  return [endedAt ? `${done} at ${fmtClock(endedAt)}` : done, words].filter(Boolean).join('. ')
}

export function tradeSource({ kind, segment, line, number }: TradeLine): string {
  // The line of an account's trade is the app's own number, which nobody can look up at the broker.
  if (kind === null) return ['XTS account', segment, number && `trade ${number}`].filter(Boolean).join(', ')
  return [`Trade file of ${kind}`, segment, line !== null && `line ${line}`, number && `trade ${number}`].filter(Boolean).join(', ')
}
