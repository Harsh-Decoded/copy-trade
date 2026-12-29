// The end-of-day reports and the Excel downloads: the shapes, the commands and what the pages read. The keys start with
// ['daily'], which lib/engine/live.ts reads again on a change.
import { keepPreviousData, queryOptions } from '@tanstack/react-query'
import { call, saveFile, shell } from './api'
import type { Mode } from './types'

/** Exact rupees, such as `4120.50`, before brokerage and taxes. */
export type Money = { booked: string; open: string; total: string }

export type ClientDay = {
  name: string
  account: string
  masters: string[]
  orders: number
  filled: number
  money: Money
  /** False when a price was missing, so that the open result is not complete. */
  is_complete: boolean
}

export type OpenPosition = {
  client: string
  master: string
  contract: string
  segment: string
  product: string
  has: number
  should_have: number
  why: string | null
  price: string | null
  open: string | null
}

export type DayProblem = {
  at: string
  is_red: boolean
  title: string
  details: string | null
  /** Null when it was not dealt with yet. */
  done_at: string | null
  /** Null when it was solved by itself. */
  done_by: string | null
}

export type Missed = {
  at: string
  master: string
  contract: string
  bought: number
  sold: number
  reasons: { words: string; clients: string[]; is_left_open: boolean }[]
}

export type Report = {
  made_at: string
  /** Null when the app made it by itself. */
  made_by: string | null
  is_late: boolean
  /** False when it was made while the exchanges were still open. */
  is_of_whole_day: boolean
  content: {
    clients: ClientDay[]
    total: Money
    open: OpenPosition[]
    /** Intraday positions that a report of the whole day leaves out of `open`. */
    closed_by_broker: number
    problems: DayProblem[]
    not_mirrored: Missed[]
    counts: { orders: number; filled: number; master_trades: number; not_mirrored: number; problems_open: number }
    has_live_prices: boolean
  }
  file: string | null
  file_problem: string | null
}

export type Reports = {
  today: string
  day: string
  mode: Mode
  modes: Mode[]
  /** The days with a report, newest first. */
  days: string[]
  report: Report | null
  /** Indian time, `16:00`; null when it is switched off. */
  report_at: string | null
  is_trading_day: boolean
}

export type ReportsAsk = {
  /** Null for today, or for the last report on a day without trading. */
  day: string | null
  /** Null for the mode that runs now. */
  mode: Mode | null
}

export type DownloadDraft = {
  orders: boolean
  trades: boolean
  positions: boolean
  actions: boolean
  from: string
  to: string
  mode: Mode
}

export type DownloadLook = {
  /** The modes that have records at all. */
  modes: Mode[]
  trading_days: number
  rows: number
  /** What has to be corrected first, field by field. */
  wrong: Record<string, string>
  today: string
}

export const reports = {
  read: (query: ReportsAsk) => call<Reports>('reports', { query }),
  /** Today's, until this moment. */
  make: () => call<Reports>('report_make'),
  open: (day: string, mode: Mode) => shell<void>('report_open', { day, mode }),
  look: (draft: DownloadDraft) => call<DownloadLook>('download_look', { draft }),
  /** Gives the name of the file, or null when the file window was closed. */
  download: (draft: DownloadDraft) => saveFile({ what: 'download', draft }),
}

export const reportsQuery = (ask: ReportsAsk) => queryOptions({ queryKey: ['daily', 'reports', ask], queryFn: () => reports.read(ask) })

/** The numbers of the last choice stay until the new ones are there. */
export const downloadLookQuery = (draft: DownloadDraft) =>
  queryOptions({
    queryKey: ['daily', 'download', draft],
    queryFn: () => reports.look(draft),
    enabled: draft.from !== '' && draft.to !== '',
    placeholderData: keepPreviousData,
    gcTime: 0,
  })
