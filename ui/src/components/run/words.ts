// What the state of mirroring is called on the screens, and how a trade of a master is written.
import type { Tone } from '@/components/app/badges'
import type { MirroringView, Mode, Run, RunView, StepLine } from '@/lib/engine/mirroring'
import { count, fmtWhen } from '@/lib/format'

export const RUN: Record<Run, { words: string; tone: Tone }> = {
  running: { words: 'Running', tone: 'ok' },
  paused: { words: 'Paused', tone: 'warning' },
  stopped: { words: 'Stopped', tone: 'neutral' },
}

export const MODE: Record<Mode, string> = { test: 'TEST', live: 'LIVE' }

export const SIDE: Record<StepLine['side'], string> = { buy: 'BUY', sell: 'SELL', both: 'BOTH' }

/** `1.1 s` from milliseconds. */
export const seconds = (ms: number): string => `${(ms / 1000).toFixed(ms < 100_000 ? 1 : 0)} s`

/** The line under the title of the Dashboard. */
export function runSentence({ mode, run, since, by }: RunView, today: string): string {
  const pretend = mode === 'test' ? 'TEST: orders are pretend, nothing goes to the broker.' : 'LIVE: orders go to the broker.'
  switch (run) {
    case 'running':
      return `${pretend} Running since ${fmtWhen(since, today)}.`
    case 'paused':
      return `${MODE[mode]}. Paused since ${fmtWhen(since, today)}${by ? ` by ${by}` : ''}. Nothing is mirrored, exits included.`
    case 'stopped':
      return `${MODE[mode]}. Stopped. The trades of the masters are counted, nothing is mirrored.`
  }
}

/** What a person must know besides the problems: a pause that lasts, or that the app was away. */
export function runNote({ run: { run, since, by, words }, missed_in_pause: missed, positions }: MirroringView, today: string) {
  if (run === 'paused') {
    const who = by ? `${by} paused it at ${fmtWhen(since, today)}. ` : ''
    const since_then = missed === 0 ? 'No trade was missed since then.' : `${count(missed, 'trade')} of the masters ${missed === 1 ? 'was' : 'were'} not mirrored since then.`
    return { tone: 'warning', title: 'Mirroring is paused: exits are not sent either', text: who + since_then } as const
  }
  if (run === 'stopped' && words) {
    const holds = positions === 0 ? 'Clients hold nothing.' : `Clients hold ${count(positions, 'position')}.`
    return {
      tone: positions === 0 ? 'warning' : 'bad',
      title: `${words}, and mirroring is stopped`,
      text: `${holds} What the masters trade meanwhile is counted, not mirrored. Press Start to go on.`,
    } as const
  }
  return null
}

/** `bought 20`, for a sentence. */
export const didWords = ({ side, units }: Pick<StepLine, 'side' | 'units'>): string =>
  `${side === 'buy' ? 'bought' : side === 'sell' ? 'sold' : 'bought and sold'} ${units.toLocaleString('en-IN')}`
