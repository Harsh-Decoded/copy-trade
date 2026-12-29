// The commands of the Risk page and what they answer. Amounts are whole rupees without a sign; results are the engine's
// exact rupees, such as `-1240.50`.
import { queryOptions } from '@tanstack/react-query'
import { call } from './api'

export type LimitSide = 'loss' | 'profit'

export type RiskState =
  | { is: 'only_closing'; side: LimitSide; limit: number; result: string; at: string }
  | { is: 'not_watched'; since: string }
  | { is: 'no_limits' }
  | { is: 'near'; percent: number }
  | { is: 'trading' }

export type ClientRisk = {
  id: number
  name: string
  account: string
  /** The limits for every day. */
  is_on: boolean
  loss: number | null
  profit: number | null
  version: number
  /** The limits that count now; others when an admin allowed the client again today. */
  loss_now: number | null
  profit_now: number | null
  /** Null while a part of it is not known. */
  result: string | null
  state: RiskState
  warned_at: string | null
}

export type RiskView = {
  mode: 'test' | 'live'
  at_limit: { closes: boolean; version: number }
  clients: ClientRisk[]
}

export type LimitsDraft = { client_id: number; is_on: boolean; loss: string; profit: string; version: number }

export const riskCalls = {
  overview: () => call<RiskView>('risk_overview'),
  saveLimits: (draft: LimitsDraft) => call<void>('risk_save_limits', { draft }),
  saveAtLimit: (closes: boolean, version: number) => call<void>('risk_save_at_limit', { closes, version }),
  /** `limit` counts for today; null is none for the rest of the day. */
  allowAgain: (id: number, limit: string | null) => call<void>('risk_allow_again', { id, limit }),
}

/** The engine tells about every change; the clock alone starts a new day. */
const CLOCK_AGAIN_MS = 5_000

export const riskQuery = queryOptions({ queryKey: ['risk'], queryFn: riskCalls.overview, refetchInterval: CLOCK_AGAIN_MS })
