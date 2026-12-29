// What the engine's values are called on the screens.
import { brand } from '../brand'
import { fmtHm } from '../format'
import type { AccessRight, AccountsView, ActionRow, EndReason, Mark, MarketDataView, Segment, UserView } from './types'

export const RIGHTS: { value: AccessRight; words: string; allows: string }[] = [
  { value: 'everything', words: 'Everything', allows: 'Also changes users, clients, limits, the master and all settings' },
  { value: 'daily_work', words: 'Daily work', allows: 'Start, stop, pause, correct, close, cancel and XTS login. No settings' },
  { value: 'only_look', words: 'Only look', allows: 'Sees the pages, presses nothing, can change the own password' },
]

export const rightWords = (right: AccessRight): string => RIGHTS.find((r) => r.value === right)!.words

export const SEGMENTS: { value: Segment; words: string }[] = [
  { value: 'nse_fo', words: 'NSE F&O' },
  { value: 'bse_fo', words: 'BSE F&O' },
  { value: 'nse_cash', words: 'NSE cash' },
  { value: 'bse_cash', words: 'BSE cash' },
]

export const segmentWords = (segment: Segment): string => SEGMENTS.find((s) => s.value === segment)!.words

const WORSE: Mark['light'][] = ['none', 'ok', 'warn', 'bad']

/** The XTS light at the top: the worse one of the log ins and of Market Data, with the words of both. */
export function xtsLight(accounts: Pick<AccountsView, 'light'> | undefined, prices: Pick<MarketDataView, 'light'> | undefined): Mark {
  if (!accounts || !prices) return { light: 'none', words: 'not known' }
  const light = WORSE[Math.max(WORSE.indexOf(accounts.light.light), WORSE.indexOf(prices.light.light))]!
  return { light, words: `log ins: ${accounts.light.words}. Market Data: ${prices.light.words}` }
}

/** The Who column: the user ID, or the app itself. */
export function whoWords(row: ActionRow): string {
  switch (row.actor) {
    case 'person':
      return row.user_id ?? ''
    case 'system':
      return brand.product
    case 'windows_user':
      return `${row.name} (Windows)`
    case 'unknown':
      return 'Unknown'
  }
}

/** What was done, after the name: "Asha Mehta changed the user vikram". */
const DONE: Record<string, (subject: string) => string> = {
  app_started: () => 'started',
  app_stopped: () => 'stopped',
  first_admin: () => 'created the first admin',
  log_in: () => 'logged in',
  log_out: () => 'logged out',
  own_password: () => 'chose an own password',
  own_password_changed: () => 'changed the own password',
  colours: () => 'changed the colours',
  user_added: (user) => `added the user ${user}`,
  user_changed: (user) => `changed the user ${user}`,
  user_password: (user) => `set a new password for ${user}`,
  user_logged_out: (user) => `logged out ${user}`,
  user_unlocked: (user) => `unlocked ${user}`,
  user_switched_off: (user) => `switched off ${user}`,
  user_switched_on: (user) => `switched on ${user}`,
  user_deleted: (user) => `deleted the user ${user}`,
  master_source_added: () => 'set up master files',
  master_source_changed: () => 'changed the master files',
  master_source_on: () => 'switched on master files',
  master_source_off: () => 'switched off master files',
  master_test_read: () => 'did a test read of the master files',
  master_changed: () => 'changed the master',
  master_line_seen: () => 'marked a line as seen',
  master_file_decided: () => 'decided about a file written again',
  master_account_added: () => 'set up a master account',
  master_account_changed: () => 'changed a master account',
  master_account_tested: () => 'did a test read of a master account',
  master_account_compared: () => 'compared a master account with the files',
  master_position_decided: () => 'decided about positions of the master',
  master_went_on: () => 'went on with the app’s count of the master',
  master_compared_again: () => 'compared the positions of the master again',
  xts_log_in_added: () => 'added an XTS log in',
  xts_log_in_changed: () => 'changed an XTS log in',
  xts_log_in_deleted: () => 'deleted an XTS log in',
  xts_log_in_tested: () => 'tested an XTS log in',
  xts_logged_in: () => 'logged in to XTS',
  xts_logged_out: () => 'logged out of XTS',
  client_added: () => 'added a client',
  client_changed: () => 'changed a client',
  client_on: () => 'switched on a client',
  client_off: () => 'switched off a client',
  client_deleted: () => 'deleted a client',
  client_tested: () => 'tested a client',
  market_data_tested: () => 'tested Market Data',
  market_data_changed: () => 'changed the Market Data log in',
  market_data_logged_in: () => 'logged in to Market Data',
  market_data_logged_out: () => 'logged out of Market Data',
  contracts_loaded: () => 'loaded the contract list',
  mirroring_started: () => 'started mirroring',
  mirroring_paused: () => 'paused mirroring',
  mirroring_resumed: () => 'resumed mirroring',
  mirroring_stopped: () => 'stopped mirroring',
  mirror_rules_changed: () => 'changed the rules of mirroring',
  mirror_rules_seen: () => 'looked at the rules of mirroring',
  problem_done: () => 'marked a problem as done',
  admin_password_reset: (user) => `reset the password of ${user}`,
  end_of_day_changed: () => 'changed the end-of-day settings',
  old_files_deleted: () => 'deleted old files',
  start_with_windows_on: () => 'switched on the start with Windows',
  start_with_windows_off: () => 'switched off the start with Windows',
  second_folder_changed: () => 'changed the second backup folder',
  backup_made: () => 'made a backup',
  backup_restored: () => 'restored a backup',
  report_made: () => 'made the end-of-day report',
  downloaded: () => 'downloaded an Excel file',
  client_list_saved: () => 'saved the client list',
  client_list_loaded: () => 'loaded a client list',
  problem_file_saved: () => 'saved a problem file',
  office_pcs_on: () => 'let office PCs in',
  office_pcs_off: () => 'let office PCs in no more',
  office_port_changed: () => 'changed the port for office PCs',
  office_code_made: () => 'made a connection code for an office PC',
  office_pc_connected: () => 'connected an office PC',
  office_pc_removed: () => 'removed an office PC',
}

const NOTICED: Record<string, string> = {
  master_folder_lost: 'The master folder cannot be reached',
  master_folder_back: 'The master folder answers again',
  master_file_written_again: 'A master file was written again',
  master_account_lost: 'The broker does not answer for a master account',
  master_account_back: 'The broker answers again for a master account',
  master_earlier_different: 'Earlier positions of the master differ',
  master_trade_missing: 'A trade of the master is missing at the broker',
  xts_key_taken: 'Another program logged in with a key',
  market_data_stopped: 'Market Data stopped',
  second_folder_lost: 'The second backup folder cannot be reached',
  second_folder_back: 'The second backup folder answers again',
}

/** One action as a sentence for the bar at the bottom. */
export function actionSentence(row: ActionRow): string {
  if (!row.done && row.action === 'log_in') {
    const who = row.user_id ?? 'An unknown user ID'
    return row.details.includes('Locked until') ? `${who} is locked after 5 wrong tries` : `${who} could not log in`
  }
  // What the app noticed by itself reads better without its name in front.
  const noticed = NOTICED[row.action]
  if (noticed) return `${noticed}: ${row.details}`
  const who = row.actor === 'person' ? (row.name ?? row.user_id ?? '') : whoWords(row)
  const done = row.done ? DONE[row.action]?.(row.subject ?? '') : undefined
  return done ? `${who} ${done}` : `${who}: ${row.title}`
}

/** Why the log in page is there without the person having pressed Log out. */
export const ENDED: Record<EndReason, string> = {
  idle: 'You were logged out after 12 hours without use.',
  by_admin: 'An admin changed your user or logged you out.',
  password_changed: 'Your password was changed somewhere else.',
  away: 'This PC had no connection to the main PC for 10 minutes, or the app was opened again on the main PC.',
  pc_out: 'This PC is not let in any more.',
}

export type UserStateWords = { words: string; tone: 'ok' | 'warning' | 'neutral' }

export function userState(user: UserView, now: number): UserStateWords {
  if (user.state === 'switched_off') return { words: 'Switched off', tone: 'neutral' }
  if (isLocked(user, now)) return { words: `Locked until ${fmtHm(user.locked_until!)}`, tone: 'warning' }
  return { words: 'On', tone: 'ok' }
}

export const isLocked = (user: UserView, now: number): boolean => user.locked_until !== null && Date.parse(user.locked_until) > now

/** Two letters for the round badge: "Asha Mehta" gives AM, "Asha" gives A. */
export function initials(name: string): string {
  const words = name.split(/\s+/).filter(Boolean)
  const first = words[0]?.[0] ?? ''
  const last = words.length > 1 ? (words.at(-1)?.[0] ?? '') : ''
  return (first + last).toUpperCase()
}
