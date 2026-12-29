// A master that is one XTS account: what the engine tells about it, and its commands.
import { queryOptions } from '@tanstack/react-query'
import { call } from './api'
import type { Mark, Product, Segment, SegmentView } from './types'

export type AccountSource = {
  account: string
  log_in_id: number
  /** The name of the log in it is read through. */
  log_in: string
  count_from: string
  chosen: Segment[]
  version: number
  mark: Mark
  last_read_at: string | null
  segments: SegmentView[]
  /** When the earlier positions were last compared with the broker's list, and whether that was today. */
  compared_at: string
  is_compared: boolean
  /** How that ended: the same numbers, a person decided about differences, or a person went on without it. */
  comparison: 'same' | 'decided' | 'went_on'
  notices: AccountNotice[]
  questions: PositionQuestion[]
  /** Rows of the broker's list that are not counted. */
  other_accounts: number
  other_segments: number
  from_this_app: number
}

export type AccountNotice =
  | { about: 'no_answer'; since: string; problem: string }
  | { about: 'logged_out'; why: 'logged_out' | 'key_taken' | 'key_refused' | 'unsteady'; since: string; words: string | null }
  | { about: 'no_contracts'; segments: string[]; trades: number }
  | { about: 'not_compared'; is_not_readable: boolean }
  /** `missed_since`: the first day of which trades of the master may be missing. */
  | { about: 'different'; count: number; missed_since: string | null }
  | { about: 'missing'; count: number; since: string }
  | { about: 'not_read'; count: number }

/** A contract whose new trades wait until a person decides. */
export type PositionQuestion = {
  id: number
  about: 'earlier' | 'shares' | 'missing'
  contract: string
  segment: string
  product: Product
  /** What the app counted. For a missing trade: the position with it. */
  app: number
  /** What the broker says. For a missing trade: the position without it. Null: the broker never names it. */
  broker: number | null
  trade: { at: string; is_buy: boolean; units: number; price: string; number: string } | null
  asked_at: string
}
export type PositionAnswer = 'broker' | 'app'
export type PositionDecision = { id: number; answer: PositionAnswer }

export type AccountDraft = { log_in_id: number; account: string; segments: Segment[]; version: number | null }

export type AccountTrade = { at: string; contract: string; product: Product; is_buy: boolean; units: number; price: string; number: string | null }
export type AccountPosition = { contract: string; product: Product; earlier_days: number; bought_today: number; sold_today: number; now: number }

export type AccountRead = {
  account: string
  log_in: string
  at: string
  trades: number
  /** Indian times, such as "09:15:03". */
  first: string | null
  last: string | null
  not_read: number
  lines: { segment: string; line: number | null; reason: string; text: string | null }[]
  positions: AccountPosition[]
  /** The trades themselves, newest first. */
  rows: AccountTrade[]
  other_segments: number
  /** The masters whose files of today have trades of this account. */
  in_files_of: string[]
}

export type SegmentCompared = {
  segment: Segment
  name: string
  /** Why it cannot be compared. */
  problem: string | null
  in_files: number
  at_broker: number
  in_both: number
  only_files: number
  only_account: number
  different: number
}

export type FilesCompared = {
  account: string
  at: string
  day: string
  segments: SegmentCompared[]
  in_both: number
  only_files: AccountTrade[]
  only_account: AccountTrade[]
  /** One trade number with other numbers in the two. */
  different: { account: AccountTrade; files: AccountTrade }[]
  not_read: number
}

export const accountSource = {
  codes: (log_in: number) => call<string[]>('master_account_codes', { logIn: log_in }),
  testRead: (master: number, draft: AccountDraft) => call<AccountRead>('master_account_test_read', { master, draft }),
  testReadSaved: (master: number) => call<AccountRead>('master_account_test_read_saved', { master }),
  save: (master: number, draft: AccountDraft) => call<void>('master_account_save', { master, draft }),
  compareFiles: (master: number, folder: string) => call<FilesCompared>('master_account_compare_files', { master, folder }),
  decide: (master: number, decisions: PositionDecision[]) => call<void>('master_account_decide', { master, decisions }),
  goOn: (master: number) => call<void>('master_account_go_on', { master }),
  compareAgain: (master: number) => call<void>('master_account_compare_again', { master }),
}

/** The accounts of a log in that can become a master. Asked again each time the form opens. */
export const accountCodesQuery = (log_in: number | null) =>
  queryOptions({
    queryKey: ['master-account-codes', log_in],
    queryFn: () => accountSource.codes(log_in!),
    enabled: log_in !== null,
    gcTime: 0,
  })
