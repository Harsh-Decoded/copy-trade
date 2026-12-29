// The numbers and sentences of the Risk page.
import type { Tone } from '@/components/app/badges'
import type { ClientRisk, LimitsDraft, LimitSide, RiskView } from '@/lib/engine/risk'
import { fmtClock, fmtTime, signedRupees } from '@/lib/format'

/** The part of the loss limit at which the app warns once a day (rule 29). */
export const WARN_AT = 0.8

const grouped = (whole: number) => whole.toLocaleString('en-IN')

/** `₹5,000`. */
export const amount = (rupees: number): string => `₹${grouped(rupees)}`

/** `−₹5,000` for a loss limit, `+₹8,000` for a profit limit. */
export const limitWords = (side: LimitSide, rupees: number): string => `${side === 'loss' ? '−' : '+'}${amount(rupees)}`

/** What a person typed, such as `₹10,000`; null when it is empty or no number. */
export function typed(text: string): number | null {
  const digits = text.replace(/[₹,\s]/g, '')
  return /^\d+$/.test(digits) && Number(digits) > 0 ? Number(digits) : null
}

export const asTyped = (rupees: number | null): string => (rupees === null ? '' : grouped(rupees))

/** The form with the saved limits. The first time it opens, the limits are switched on. */
export const draftOf = (client: ClientRisk): LimitsDraft => ({
  client_id: client.id,
  is_on: client.version === 0 || client.is_on,
  loss: asTyped(client.loss),
  profit: asTyped(client.profit),
  version: client.version,
})

/** The limit in the form that the result has already reached, so that saving it stops the client at once. */
export function passedNow(draft: LimitsDraft, client: ClientRisk): string | null {
  if (!draft.is_on || client.result === null || client.state.is === 'only_closing') return null
  const now = Number(client.result)
  // The limit of today, after the client was allowed again, stays until the normal one is changed or switched on.
  const counts = (side: LimitSide) => (client.is_on && typed(draft[side]) === client[side] ? client[`${side}_now`] : typed(draft[side]))
  const [loss, profit] = [counts('loss'), counts('profit')]
  if (loss !== null && now <= -loss) return amount(loss)
  if (profit !== null && now >= profit) return amount(profit)
  return null
}

export type StateWords = { tone: Tone; words: string; more?: string }

export function stateWords({ state, is_on, warned_at }: ClientRisk): StateWords {
  switch (state.is) {
    case 'only_closing':
      return { tone: 'bad', words: 'Only closing', more: `${signedRupees(state.result)} at ${fmtTime(state.at)}` }
    case 'not_watched':
      return { tone: 'bad', words: 'Not watched', more: `Not known since ${fmtTime(state.since)}` }
    case 'near':
      return { tone: 'warning', words: `${state.percent}% of the loss limit`, more: warned_at ? `Warned at ${fmtClock(warned_at)}` : undefined }
    case 'no_limits':
      return { tone: 'neutral', words: is_on ? 'No limit set' : 'Limits off' }
    case 'trading':
      return { tone: 'ok', words: 'Trading' }
  }
}

/** How a limit of today differs from the one for every day, after an admin allowed the client again. */
export function todayWords(normal: number | null, now: number | null, isOn: boolean): string | null {
  if (now !== null && (!isOn || normal === null)) return 'only today'
  if (!isOn || normal === null || normal === now) return null
  return now === null ? 'none today' : `normally ${amount(normal)}`
}

/** How much of the bar is filled: the part of the limit that is used, from 0 to 1. Nothing without a limit. */
export function used(client: ClientRisk): { side: LimitSide; part: number } | null {
  if (client.result === null) return null
  const now = Number(client.result)
  const side: LimitSide = now < 0 ? 'loss' : 'profit'
  const limit = side === 'loss' ? client.loss_now : client.profit_now
  return now === 0 || limit === null ? null : { side, part: Math.min(1, Math.abs(now) / limit) }
}

export const aboutPage = (mode: RiskView['mode']): string =>
  mode === 'live'
    ? 'The broker’s result of the whole account today, before brokerage and taxes. A client that reaches a limit gets no new trades.'
    : 'In TEST the result of the pretend trades today, before brokerage and taxes. A client that reaches a limit gets no new trades.'
