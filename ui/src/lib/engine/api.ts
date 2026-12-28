// The engine's commands, called through the desktop shell. A failed command rejects with an EngineError that carries the
// engine's problem.
import { invoke } from '@tauri-apps/api/core'
import type {
  About,
  AccessRight,
  ActionsPage,
  ActionsQuery,
  AdminToReset,
  AppState,
  Colours,
  Dashboard,
  LogPage,
  LogQuery,
  Problem,
  Seen,
  UserChange,
  UserView,
} from './types'

export class EngineError extends Error {
  readonly problem: Problem
  constructor(problem: Problem) {
    super(problem.detail)
    this.name = 'EngineError'
    this.problem = problem
  }
}

const isProblem = (v: unknown): v is Problem =>
  typeof v === 'object' && v !== null && 'detail' in v && typeof v.detail === 'string' && 'code' in v

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(command, args)
  } catch (e) {
    if (isProblem(e)) throw new EngineError(e)
    throw new Error(typeof e === 'string' ? e : 'The app did not answer.', { cause: e })
  }
}

export const engine = {
  appState: () => call<AppState>('app_state'),
  retryStartup: () => call<void>('retry_startup'),
  openLogFolder: () => call<void>('open_log_folder'),
  quit: () => call<void>('quit'),
  used: () => call<void>('used'),
  about: () => call<About>('about'),

  createFirstAdmin: (form: { user_id: string; name: string; password: string }) => call<void>('create_first_admin', { form }),
  logIn: (form: { user_id: string; password: string }) => call<void>('log_in', { form }),
  logOut: () => call<void>('log_out'),
  changeOwnPassword: (form: { password_now: string; new_password: string }) => call<void>('change_own_password', { form }),
  setColours: (colours: Colours) => call<void>('set_colours', { colours }),
  adminsToReset: () => call<AdminToReset[]>('admins_to_reset'),
  resetAdminPassword: (form: { user_id: string; password: string }) => call<void>('reset_admin_password', { form }),
  cancelReset: () => call<void>('cancel_reset'),

  dashboard: () => call<Dashboard>('dashboard'),
  actions: (query: ActionsQuery) => call<ActionsPage>('actions', { query }),
  appLog: (query: LogQuery) => call<LogPage>('app_log', { query }),
  users: () => call<UserView[]>('users'),
  addUser: (form: { user_id: string; name: string; right: AccessRight; password: string }) => call<void>('add_user', { form }),
  changeUser: (seen: Seen, change: UserChange) => call<void>('change_user', { seen, change }),
}
