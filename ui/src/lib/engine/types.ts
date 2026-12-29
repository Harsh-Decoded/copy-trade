// The JSON shapes of the engine and the desktop shell (src-tauri/src/view.rs and the engine's view types). Names are
// the engine's own, snake_case.

import type { AccountSource } from './account-source'
import type { NoMainPc, OfficePc } from './office'

export type AccessRight = 'everything' | 'daily_work' | 'only_look'
export type Permission = 'see_pages' | 'own_account' | 'daily_work' | 'change_settings' | 'manage_users'
export type Colours = 'dark' | 'light' | 'system'

/** An error of the engine (RFC 9457). */
export type Problem = {
  status: number
  code: string
  detail: string
  trace_id: string
  /** What is wrong with a form, field by field. */
  fields?: Record<string, string>
  locked_until?: string
}

export type Version = { version: string; commit: string; built_at: string; environment: string }

export type DatabaseHealth = { state: 'up'; since: string; server: string } | { state: 'down'; since: string; problem: string }
export type Health = { database: DatabaseHealth }

export type Me = {
  user_id: string
  name: string
  right: AccessRight
  must_change: boolean
  colours: Colours
  may: Permission[]
}

export type Mode = 'test' | 'live'
export type Run = 'stopped' | 'running' | 'paused'

export type EndReason = 'idle' | 'by_admin' | 'password_changed' | 'away' | 'pc_out'

export type CheckName = 'one_copy' | 'settings' | 'log_folder' | 'database' | 'users'
export type Check = { name: CheckName; state: 'passed' | 'failed' | 'not_checked'; detail: string }
export type StartupReport = { support_number: string; checks: Check[]; has_log_folder: boolean }

export type Ready = {
  state: 'ready'
  first_admin_needed: boolean
  reset_asked: boolean
  me: Me | null
  ended: EndReason | null
  health: Health
  mode: Mode
  run: Run
  office: OfficePc | null
}

export type AppState = { revision: number; version: Version } & (
  | { state: 'starting' }
  | { state: 'stopping' }
  | { state: 'failed'; report: StartupReport; is_office_pc: boolean }
  | NoMainPc
  | Ready
)

export type EngineEvent =
  | { kind: 'health'; health: Health }
  | { kind: 'actions_changed' }
  | { kind: 'users_changed' }
  | { kind: 'master_changed' }
  | { kind: 'accounts_changed' }
  | { kind: 'market_data_changed' }
  | { kind: 'risk_changed' }
  | { kind: 'prices_changed' }
  | { kind: 'mirroring_changed' }
  | { kind: 'problems_changed' }
  | { kind: 'alert'; shows_message: boolean; plays_sound: boolean }
  | { kind: 'daily_changed' }
  | { kind: 'office_changed' }

export type About = {
  version: string
  commit: string
  built_at: string
  database: string
  data_folder: string
  log_folder: string
}

export type ActionRow = {
  action_id: number
  at: string
  actor: 'person' | 'system' | 'windows_user' | 'unknown'
  user_id: string | null
  name: string | null
  right: AccessRight | null
  pc: string
  action: string
  title: string
  done: boolean
  reason: string | null
  subject: string | null
  details: string
  before: unknown
  after: unknown
  trace_id: string
}

export type Dashboard = {
  users: number
  admins: number
  free_disk: { words: string | null; low: boolean }
  latest: ActionRow[]
}

export type WhoFilter = { kind: 'person'; user_id: string } | { kind: 'system' }
export type ActionsSort = 'time' | 'who' | 'action' | 'result'
export type ActionsQuery = {
  day: string | null
  who: WhoFilter | null
  search: string
  sort_by: ActionsSort
  ascending: boolean
  page: number
}
export type ActionsPage = {
  rows: ActionRow[]
  total: number
  page: number
  page_rows: number
  people: { user_id: string; name: string }[]
  first_at: string | null
}

export type LogLevelFilter = 'everything' | 'info_and_up' | 'warnings_and_errors'
export type LogQuery = { day: string | null; level: LogLevelFilter; search: string; before: number | null }
export type LogLine = {
  offset: number
  at: string | null
  level: string | null
  event: string | null
  message: string | null
  trace_id: string | null
  /** Every field as written: its name and its value in JSON. */
  fields: { name: string; value: string }[]
  text: string
  unreadable: boolean
}
export type LogPage = { day: string | null; days: string[]; lines: LogLine[]; older: number | null }

export type UserView = {
  user_id: string
  name: string
  right: AccessRight
  state: 'on' | 'switched_off'
  locked_until: string | null
  must_change: boolean
  last_login_at: string | null
  version: number
}

export type Seen = { user_id: string; version: number }

/** What an admin does with one user. */
export type UserChange =
  | { kind: 'values'; name: string; right: AccessRight }
  | { kind: 'password'; password: string }
  | { kind: 'log_out' }
  | { kind: 'unlock' }
  | { kind: 'switch_off' }
  | { kind: 'switch_on' }
  | { kind: 'delete' }

export type AdminToReset = { user_id: string; name: string }

// --- The master's trade files -----------------------------------------------------------------------------------------

/** Which dealer software writes the files. */
export type FileKind = 'xts' | 'gets'
export type Segment = 'nse_fo' | 'bse_fo' | 'nse_cash' | 'bse_cash'
export type Mark = { light: 'none' | 'ok' | 'warn' | 'bad'; words: string }

/** Which column of a line holds which value, counted from 0. The engine names the values. */
export type Layout = { separator: 'comma' | 'pipe'; price_unit: 'rupees' | 'paise'; columns: Record<string, number> }
export type Columns = Partial<Record<Segment, Layout[]>>

export type SegmentView = { segment: Segment; name: string; trades: number | null; last_trade: string | null; mark: Mark }
export type SourceView = {
  kind: FileKind
  is_on: boolean
  account: string
  folder: string
  count_from: string
  chosen: Segment[]
  changed_columns: Columns
  version: number
  mark: Mark
  last_read_at: string | null
  segments: SegmentView[]
}

export type WrittenAgain = {
  id: number
  kind: FileKind
  segment: Segment
  name: string
  day: string
  since: string
  account: string
  trades_before: number
  trades_now: number
  contracts: number
  differences: { contract: string; before: number; now: number }[]
}

/** Something a person must know or do. */
export type Notice =
  | { about: 'folder_lost'; kind: FileKind; folder: string; since: string; problem: string }
  | { about: 'cannot_open'; kind: FileKind; segment: string; problem: string }
  | ({ about: 'written_again' } & WrittenAgain)
  | { about: 'lines_not_read'; count: number }
  | { about: 'no_file'; kind: FileKind; segments: string[] }
  | { about: 'no_holidays'; year: number }

export type MasterView = {
  id: number
  name: string
  version: number
  light: Mark
  title: string | null
  sources: SourceView[]
  /** Set for a master that is one XTS account; it has no files then. */
  account: AccountSource | null
  notices: Notice[]
  positions: number
  trades_today: number
  lines_not_read: number
  latest: Latest | null
  /** Why another account cannot become this master now. */
  in_the_way: string | null
}

/** Every master; there can be many, each with its own clients. */
export type MastersView = {
  light: Mark
  title: string | null
  masters: MasterView[]
  latest: Latest | null
}

/** A new master, or another name for one. */
export type MasterName = {
  id: number | null
  name: string
  version: number | null
}

export type MasterPosition = {
  contract: string
  segment: string
  product: Product
  from: FileKind[]
  earlier_days: number
  bought_today: number
  sold_today: number
  now: number
  /** Null when no trade tells of the position. */
  last_trade_at: string | null
}

export type MasterTrade = {
  at: string
  from: FileKind[]
  contract: string
  product: Product
  is_buy: boolean
  units: number
  price: string
  order: string | null
  read_after_tenths: number
}

export type MasterLine = {
  id: number
  read_at: string
  file: string
  day: string
  line: number | null
  /** How many later lines with the same reason this entry stands for. */
  more: number
  reason: string
  text: string | null
  seen_at: string | null
  seen_by: string | null
}

/** What a folder holds for a segment. */
export type SegmentLook = {
  segment: Segment
  name: string
  has_sample: boolean
  day: string | null
  is_today: boolean
  problem: string | null
  columns: number
  /** Which of `layouts` the last line has. */
  layout: number
  layouts: Layout[]
  values: { value: string; name: string; column: number }[]
  cells: string[]
}

export type SourceDraft = {
  kind: FileKind
  account: string
  folder: string
  count_from: string
  segments: Segment[]
  columns: Columns
  version: number | null
}

export type MasterChange = {
  accounts: Partial<Record<FileKind, string>>
  count_from: string
  versions: Partial<Record<FileKind, number>>
}

export type TestRead = {
  kind: FileKind
  account: string
  at: string
  segments: {
    segment: Segment
    name: string
    day: string | null
    problem: string | null
    lines: number
    trades: number
    other_lines: number
    not_read: number
    first: string | null
    last: string | null
  }[]
  positions: { contract: string; bought: number; sold: number; net: number }[]
  not_read: { segment: string; line: number | null; reason: string; text: string | null }[]
  can_save: boolean
}

export type Decision = { kind: FileKind; segment: Segment; day: string; id: number; choice: 'new_file' | 'earlier_count' }

// --- The XTS log ins and the clients ------------------------------------------------------------------------------------

export type LogInView = {
  id: number
  name: string
  server: string
  is_encrypted: boolean
  api_version: string
  user_id: string
  kind: 'investor' | 'dealer'
  /** How many client codes the broker names for the key. */
  codes: number
  clients_here: number
  state: Mark
  is_logged_in: boolean
  since: string | null
  last_answer: string | null
  version: number
}

export type Product = 'nrml' | 'mis' | 'cnc'

/** The form of a client. Numbers are as typed. */
export type ClientDraft = {
  id: number | null
  log_in_id: number
  /** The master it follows; null: not chosen yet. */
  master_id: number | null
  name: string
  is_pro: boolean
  code: string
  size_kind: 'times' | 'fixed_lots'
  size: string
  rounding: 'down' | 'nearest'
  at_least_one_lot: boolean
  largest_position: string
  largest_order: string
  segments: Segment[]
  products: Product[]
  other_product: Product | null
  low_funds: string
  version: number | null
}

export type ClientView = {
  id: number
  name: string
  account: string
  log_in: string
  is_on: boolean
  state: Mark
  size: string
  segments: string
  funds: { available: string; at: string; is_low: boolean; is_old: boolean } | null
  funds_problem: string | null
  draft: ClientDraft
}

export type AccountsNotice =
  | { about: 'key_taken'; id: number; name: string; at: string }
  | { about: 'key_refused'; id: number; name: string; words: string }
  | { about: 'no_answer'; id: number; name: string; since: string; words: string }

export type Latest = { at: string; words: string }

export type AccountsView = {
  light: Mark
  log_ins: LogInView[]
  clients: ClientView[]
  notices: AccountsNotice[]
  latest: Latest | null
}

export type LogInDraft = {
  id: number | null
  name: string
  server: string
  api_version: string
  /** Empty keeps the saved key and secret. */
  key: string
  secret: string
  version: number | null
}

type NotWorking = { result: 'refused'; words: string } | { result: 'no_answer'; words: string }
export type LogInTest = { result: 'works'; id: string; user_id: string; kind: LogInView['kind']; codes: number; allowed: string } | NotWorking
export type ClientTest = { account: string; available: string | null; funds_problem: string | null }

export type ClientRowKind = 'new' | 'changed' | 'same' | 'fault'
/** `number` is the row as Excel counts it; `account` is the code or `PRO`. */
export type ClientRow = { number: number; name: string; account: string; kind: ClientRowKind; details: string[] }
/** What an Excel file with clients would do. `id` is null when there is a fault or nothing to save. */
export type ClientListCheck = { id: string | null; file: string; read_at: string; rows: ClientRow[]; confirmed: number; not_in_file: string[] }

// --- Market Data and the contract list ----------------------------------------------------------------------------------

export type PriceRow = {
  contract: string
  segment: string
  held: number
  last: string | null
  bid: string | null
  ask: string | null
  at: string | null
  state: Mark
}

export type ListRow = { segment: string; contracts: number | null; unread: number; at: string | null; state: Mark }

export type FeedView = {
  server: string
  is_encrypted: boolean
  user_id: string
  state: Mark
  is_logged_in: boolean
  since: string | null
  followed: number
  allowed: number
  newest_at: string | null
  /** How far this PC's clock is behind the exchange; below zero it is ahead. */
  clock_behind_ms: number | null
  version: number
}

export type FeedNotice =
  | { about: 'stopped'; since: string }
  | { about: 'key_refused'; words: string }
  | { about: 'no_answer'; since: string; words: string }

export type MarketDataView = {
  light: Mark
  feed: FeedView | null
  notice: FeedNotice | null
  list_day: string
  lists: ListRow[]
  can_load_again: boolean
  prices: PriceRow[]
  latest: Latest | null
}

export type FeedDraft = { server: string; key: string; secret: string; version: number | null }
export type FeedTest = { result: 'works'; id: string; user_id: string } | NotWorking

export type InstrumentsQuery = { text: string; segments: Segment[]; only_held: boolean }
export type InstrumentRow = {
  contract: string
  segment: string
  expiry: string | null
  lot: number
  price_step: string
  freeze: number | null
  number: number
  held: number
}
export type InstrumentsView = {
  day: string
  loaded_at: string | null
  total: number
  found: number
  rows: InstrumentRow[]
  not_listed: string[]
}
