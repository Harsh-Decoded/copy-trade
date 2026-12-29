// The set-up guide: what the app itself found of each step.
import { queryOptions } from '@tanstack/react-query'
import { call } from './api'
import type { StartCheck } from './mirroring'

export type StepId = 'users' | 'master' | 'log_in' | 'clients' | 'market_data' | 'rules' | 'end_of_day' | 'start'

export type GuideStep = {
  id: StepId
  is_done: boolean
  can_be_left_out: boolean
  /** What is there, or what is still open. */
  words: string
  /** This step can only be done after that one. */
  needs_first: StepId | null
}

export type GuideView = {
  steps: GuideStep[]
  is_set_up: boolean
  /** Null while a step before the start is open. */
  start_check: StartCheck | null
  /** Indian time, null when the report is off. */
  report_at: string | null
  has_second_folder: boolean
}

export const guide = {
  view: () => call<GuideView>('guide'),
  rulesSeen: () => call<void>('guide_rules_seen'),
}

/** Most steps change on another page, and some by the clock alone. */
const AGAIN_MS = 5_000
/** The check before the start looks at every connection, so not that often once everything is there. */
const AGAIN_WHEN_SET_UP_MS = 60_000

/** Only for a person with the right to change settings. */
export const guideQuery = (may: boolean) =>
  queryOptions({
    queryKey: ['daily', 'guide'],
    queryFn: guide.view,
    enabled: may,
    refetchInterval: (query) => (query.state.data?.is_set_up ? AGAIN_WHEN_SET_UP_MS : AGAIN_MS),
  })
