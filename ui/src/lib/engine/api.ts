// The engine, called through the desktop shell. On an office PC the shell sends a call on to the main PC (part 10), so a
// page never knows where it runs. A failed call rejects with an EngineError that carries the engine's problem.
import { invoke } from '@tauri-apps/api/core'
import type {
  About,
  AccessRight,
  AccountsView,
  ActionsPage,
  ActionsQuery,
  AdminToReset,
  AppState,
  ClientDraft,
  ClientListCheck,
  ClientTest,
  Colours,
  Dashboard,
  Decision,
  FeedDraft,
  FeedTest,
  FileKind,
  InstrumentsQuery,
  InstrumentsView,
  LogInDraft,
  LogInTest,
  LogPage,
  LogQuery,
  MarketDataView,
  MasterChange,
  MasterLine,
  MasterPosition,
  MasterTrade,
  MasterName,
  MastersView,
  Problem,
  Seen,
  SegmentLook,
  SourceDraft,
  TestRead,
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

async function answered<T>(answer: Promise<T>): Promise<T> {
  try {
    return await answer
  } catch (e) {
    if (isProblem(e)) throw new EngineError(e)
    throw new Error(typeof e === 'string' ? e : 'The app did not answer.', { cause: e })
  }
}

/** A call of the engine's table (crates/engine/src/calls.rs). Those of a part may stand in a file beside this one. */
export const call = <T>(name: string, args: Record<string, unknown> = {}): Promise<T> =>
  answered(invoke<T>('call', { name, arguments: JSON.stringify(args) }))

/** A command of the shell: what needs the window or this PC itself. */
export const shell = <T>(command: string, args?: Record<string, unknown>): Promise<T> => answered(invoke<T>(command, args))

/** What a person saves on the own PC. */
export type Wanted =
  | { what: 'client_list'; is_empty: boolean }
  | { what: 'download'; draft: unknown }
  | { what: 'problem_file'; draft: unknown }

/** Asks where to save, then makes the file. Gives its name, or null when the file window was closed. */
export const saveFile = (wanted: Wanted) => shell<string | null>('save_file', { wanted })

export const engine = {
  appState: () => shell<AppState>('app_state'),
  retryStartup: () => shell<void>('retry_startup'),
  openLogFolder: () => shell<void>('open_log_folder'),
  quit: () => shell<void>('quit'),
  used: () => shell<void>('used'),
  about: () => shell<About>('about'),

  createFirstAdmin: (form: { user_id: string; name: string; password: string }) => shell<void>('create_first_admin', { form }),
  logIn: (form: { user_id: string; password: string }) => shell<void>('log_in', { form }),
  logOut: () => shell<void>('log_out'),
  changeOwnPassword: (form: { password_now: string; new_password: string }) => call<void>('change_own_password', { form }),
  setColours: (colours: Colours) => call<void>('set_colours', { colours }),
  adminsToReset: () => shell<AdminToReset[]>('admins_to_reset'),
  resetAdminPassword: (form: { user_id: string; password: string }) => shell<void>('reset_admin_password', { form }),
  cancelReset: () => shell<void>('cancel_reset'),

  dashboard: () => call<Dashboard>('dashboard'),
  actions: (query: ActionsQuery) => call<ActionsPage>('actions', { query }),
  appLog: (query: LogQuery) => call<LogPage>('app_log', { query }),
  users: () => call<UserView[]>('users'),
  addUser: (form: { user_id: string; name: string; right: AccessRight; password: string }) => call<void>('add_user', { form }),
  changeUser: (seen: Seen, change: UserChange) => call<void>('change_user', { seen, change }),

  masters: () => call<MastersView>('master_overview'),
  saveMasterName: (draft: MasterName) => call<number>('master_save_name', { draft }),
  deleteMaster: (id: number, version: number) => call<void>('master_delete', { id, version }),
  masterPositions: (master: number) => call<MasterPosition[]>('master_positions', { master }),
  masterTrades: (master: number) => call<MasterTrade[]>('master_trades', { master }),
  masterLines: (master: number) => call<MasterLine[]>('master_lines', { master }),
  tryMasterNow: (master: number, kind: FileKind) => call<void>('master_try_now', { master, kind }),
  markLineSeen: (master: number, id: number) => call<void>('master_mark_seen', { master, id }),
  decideWrittenAgain: (master: number, decision: Decision) => call<void>('master_decide', { master, decision }),
  /** The folder window of Windows; null when it was closed without a choice. */
  chooseMasterFolder: (now: string) => shell<string | null>('master_choose_folder', { now }),
  lookAtMasterFolder: (master: number, kind: FileKind, folder: string) => call<SegmentLook[]>('master_look_at', { master, kind, folder }),
  testReadMaster: (master: number) => call<TestRead[]>('master_test_read_saved', { master }),
  testReadSource: (master: number, draft: SourceDraft) => call<TestRead>('master_test_read', { master, draft }),
  testReadChange: (master: number, change: MasterChange) => call<TestRead[]>('master_test_read_change', { master, change }),
  saveSource: (master: number, draft: SourceDraft) => call<void>('master_save', { master, draft }),
  switchSource: (master: number, kind: FileKind, on: boolean) => call<void>('master_switch', { master, kind, on }),
  changeMaster: (master: number, change: MasterChange) => call<void>('master_change', { master, change }),

  accounts: () => call<AccountsView>('accounts_overview'),
  logInToXts: (id: number) => call<void>('accounts_log_in', { id }),
  logOutOfXts: (id: number) => call<void>('accounts_log_out', { id }),
  logInAll: () => call<void>('accounts_log_in_all'),
  logOutAll: () => call<void>('accounts_log_out_all'),
  testLogIn: (draft: LogInDraft) => call<LogInTest>('accounts_test_log_in', { draft }),
  /** Logs a test out that is not saved. */
  cancelLogInTest: (test: string) => call<void>('accounts_cancel_test', { test }),
  saveLogIn: (draft: LogInDraft, test: string | null) => call<void>('accounts_save_log_in', { draft, test }),
  deleteLogIn: (id: number, version: number) => call<void>('accounts_delete_log_in', { id, version }),
  testClient: (draft: ClientDraft) => call<ClientTest>('accounts_test_client', { draft }),
  saveClient: (draft: ClientDraft) => call<void>('accounts_save_client', { draft }),
  switchClient: (id: number, on: boolean) => call<void>('accounts_switch_client', { id, on }),
  deleteClient: (id: number, version: number) => call<void>('accounts_delete_client', { id, version }),
  /** The name of the saved file; null when the file window was closed. */
  saveClientList: (isEmpty: boolean) => saveFile({ what: 'client_list', is_empty: isEmpty }),
  /** Opens the file window and says what the file would do; null when the window was closed. */
  checkClientList: () => shell<ClientListCheck | null>('check_client_list'),
  cancelClientList: () => call<null>('accounts_cancel_list'),
  loadClientList: (id: string) => call<{ added: number; changed: number }>('accounts_load_list', { id }),

  marketData: () => call<MarketDataView>('market_data_overview'),
  instruments: (query: InstrumentsQuery) => call<InstrumentsView>('market_data_instruments', { query }),
  logInToMarketData: () => call<void>('market_data_log_in'),
  logOutOfMarketData: () => call<void>('market_data_log_out'),
  loadContracts: () => call<void>('market_data_load_lists'),
  testMarketData: (draft: FeedDraft) => call<FeedTest>('market_data_test', { draft }),
  cancelMarketDataTest: (test: string) => call<void>('market_data_cancel_test', { test }),
  saveMarketData: (draft: FeedDraft, test: string) => call<void>('market_data_save', { draft, test }),
}
