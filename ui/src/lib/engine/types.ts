// The JSON shapes of the engine and the desktop shell (src-tauri/src/view.rs and the engine's view types). Names are
// the engine's own, snake_case.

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

export type EndReason = 'idle' | 'by_admin' | 'password_changed'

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
}

export type AppState = { revision: number; version: Version } & (
  | { state: 'starting' }
  | { state: 'stopping' }
  | { state: 'failed'; report: StartupReport }
  | Ready
)

export type EngineEvent = { kind: 'health'; health: Health } | { kind: 'actions_changed' } | { kind: 'users_changed' }

export type About = {
  version: string
  commit: string
  built_at: string
  mode: 'test'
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
