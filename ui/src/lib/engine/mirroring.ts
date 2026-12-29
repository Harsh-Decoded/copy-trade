// Mirroring and the list of problems: the shapes, the commands and what the pages read. Everything here starts with
// ['mirroring'] or ['problems'], which lib/engine/live.ts reads again on a change.
import { infiniteQueryOptions, keepPreviousData, queryOptions } from '@tanstack/react-query'
import { call } from './api'
import type { Latest, Mark, Mode, Run } from './types'

/** Someone gets no new positions since an order was refused. */
export type RefusalStop = {
  /** Null for every client. */
  client_id: number | null
  since: string
  words: string
}

export type RunView = {
  mode: Mode
  run: Run
  since: string
  /** Null when the app stopped it by itself; `words` then say why. */
  by: string | null
  words: string | null
  /** While the kill switch is on. */
  killed: { since: string; by: string | null; words: string } | null
  stops: RefusalStop[]
  /** Orders that are not over, and entries that wait for room. */
  on_their_way: number
  latest: Latest | null
}

export type ResultLine = {
  client_id: number
  client: string
  size: string
  mark: Mark
  units: number
  filled_after_ms: number | null
  words: string | null
}

/** One change of a master's position, with what each client got. */
export type StepLine = {
  id: number
  master: string
  contract: string
  segment: string
  product: string
  side: 'buy' | 'sell' | 'both'
  units: number
  price: string
  before: number
  after: number
  traded_at: string
  read_after_ms: number
  summary: Mark
  not_mirrored: number
  results: ResultLine[]
}

export type DayCounts = { steps: number; orders: number; filled: number; missed: number; left_open: number }

export type ClientResult = {
  id: number
  name: string
  account: string
  master: string | null
  is_on: boolean
  size: string
  holds: number
  against: Mark
  closed: string
  open: string
  total: string
  /** False while a price is missing. */
  is_complete: boolean
}

export type MirroringView = {
  run: RunView
  clients_on: number
  clients: ClientResult[]
  total: string
  positions: number
  missed_in_pause: number
  read_after_ms: number | null
  counts: DayCounts
  steps: StepLine[]
}

export type OrdersQuery = { day: string | null; only_problems: boolean; text: string }
export type OrdersPage = {
  mode: Mode
  day: string
  /** Days with master trades, newest first, and today. */
  days: string[]
  counts: DayCounts
  clients: { id: number; name: string; size: string }[]
  steps: StepLine[]
  has_more: boolean
}

export type TradeLine = {
  at: string
  read_at: string
  is_buy: boolean
  units: number
  price: string
  /** The kind of trade file; null when the broker's list of an XTS account gave it. */
  kind: string | null
  segment: string
  line: number | null
  number: string | null
}
export type OrderLine = {
  id: number
  at: string
  ended_at: string | null
  is_buy: boolean
  opens: boolean
  units: number
  limit: string
  state: Mark
  filled: number
  average: string | null
  words: string | null
}
export type ClientPath = { result: ResultLine; held: number; target: number; orders: OrderLine[] }
export type PathView = { mode: Mode; step: StepLine; read_at: string; trades: TradeLine[]; clients: ClientPath[] }

export type CheckAbout = 'kill_switch' | 'log_ins' | 'clock' | 'day' | 'files' | 'master' | 'contracts' | 'prices' | 'clients'
export type StartCheck = {
  mode: Mode
  can_start: boolean
  checks: { about: CheckAbout; title: string; mark: Mark }[]
  held_by_masters: number
  /** Who gets orders, by name. */
  clients: string[]
}

/** An order that is not over. */
export type OnItsWay = {
  id: number
  client_id: number
  client: string
  contract: string
  segment: string
  product: string
  why: 'mirror' | 'correct' | 'close' | 'risk'
  is_buy: boolean
  opens: boolean
  units: number
  filled: number
  limit: string
  price_changes: number
  written_at: string
  state: Mark
  /** The broker's number. */
  broker_id: string | null
  is_cancelled: boolean
}

/** The rules as typed in the form. */
export type Rules = {
  limit_percent: string
  opening_orders: string
  entry_waits: string
  mis_stop_nse_fo: string
  mis_stop_bse_fo: string
  mis_stop_nse_cash: string
  mis_stop_bse_cash: string
  shows_message: boolean
  plays_sound: boolean
  also_yellow: boolean
  after_refusal: 'go_on' | 'stop_client' | 'stop_all'
  version: number | null
}
export type RulesView = { now: Rules; usual: Rules }

export type ProblemRow = {
  id: number
  at: string
  mark: Mark
  title: string
  details: string | null
  to_do: string
  step_id: number | null
  done_at: string | null
  /** Null while it is open, and when it was solved by itself. */
  done_by: string | null
}
export type ProblemsPage = { open: number; light: Mark['light']; rows: ProblemRow[]; has_more: boolean }

export const mirroring = {
  now: () => call<RunView>('mirroring_now'),
  dashboard: () => call<MirroringView>('mirroring_dashboard'),
  orders: (query: OrdersQuery & { before: number | null }) => call<OrdersPage>('mirroring_orders', { query }),
  path: (id: number) => call<PathView>('mirroring_path', { id }),
  startCheck: () => call<StartCheck>('mirroring_start_check'),
  /** `seen` is the mode the person agreed to. */
  start: (seen: Mode) => call<void>('mirroring_start', { seen }),
  pause: () => call<void>('mirroring_pause'),
  resume: () => call<void>('mirroring_resume'),
  stop: () => call<void>('mirroring_stop'),
  switchMode: (to: Mode, typed: string) => call<void>('mirroring_switch_mode', { to, typed }),
  kill: () => call<void>('mirroring_kill'),
  release: () => call<void>('mirroring_release'),
  onTheirWay: () => call<OnItsWay[]>('mirroring_on_their_way'),
  cancel: (id: number) => call<void>('mirroring_cancel', { id }),
  cancelAll: () => call<void>('mirroring_cancel_all'),
  allowAgain: (clientId: number | null) => call<void>('mirroring_allow_again', { clientId }),
  rules: () => call<RulesView>('mirroring_rules'),
  saveRules: (draft: Rules) => call<void>('mirroring_save_rules', { draft }),
  tryAlert: (showsMessage: boolean, playsSound: boolean) => call<void>('mirroring_try_alert', { showsMessage, playsSound }),
  problems: (query: { only_open: boolean; before: number | null }) => call<ProblemsPage>('problems_list', { query }),
  markDone: (id: number) => call<void>('problems_mark_done', { id }),
}

/** The clock alone also changes what waits. */
const CLOCK_AGAIN_MS = 5_000

export const runQuery = queryOptions({ queryKey: ['mirroring', 'now'], queryFn: mirroring.now })
export const mirroringQuery = queryOptions({ queryKey: ['mirroring', 'dashboard'], queryFn: mirroring.dashboard, refetchInterval: CLOCK_AGAIN_MS })
export const onTheirWayQuery = queryOptions({ queryKey: ['mirroring', 'on-their-way'], queryFn: mirroring.onTheirWay })
export const pathQuery = (id: number) => queryOptions({ queryKey: ['mirroring', 'path', id], queryFn: () => mirroring.path(id) })
export const rulesQuery = queryOptions({ queryKey: ['mirroring', 'rules'], queryFn: mirroring.rules })

/** Looked at again each time the question is asked. */
export const startCheckQuery = queryOptions({ queryKey: ['start-check'], queryFn: mirroring.startCheck, gcTime: 0 })

export const ordersQuery = (query: OrdersQuery) =>
  infiniteQueryOptions({
    queryKey: ['mirroring', 'orders', query],
    queryFn: ({ pageParam }) => mirroring.orders({ ...query, before: pageParam }),
    initialPageParam: null as number | null,
    getNextPageParam: (page) => (page.has_more ? page.steps.at(-1)?.id : undefined),
    placeholderData: keepPreviousData,
  })

export const problemsQuery = (onlyOpen: boolean) =>
  infiniteQueryOptions({
    queryKey: ['problems', onlyOpen],
    queryFn: ({ pageParam }) => mirroring.problems({ only_open: onlyOpen, before: pageParam }),
    initialPageParam: null as number | null,
    getNextPageParam: (page) => (page.has_more ? page.rows.at(-1)?.id : undefined),
    placeholderData: keepPreviousData,
  })
