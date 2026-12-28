// What the engine's values are called on the screens.
import { brand } from '../brand'
import { fmtHm } from '../format'
import type { AccessRight, ActionRow, EndReason, UserView } from './types'

export const RIGHTS: { value: AccessRight; words: string; allows: string }[] = [
  { value: 'everything', words: 'Everything', allows: 'Also changes users, clients, limits, the master and all settings' },
  { value: 'daily_work', words: 'Daily work', allows: 'Start, stop, pause, correct, close, cancel and XTS login. No settings' },
  { value: 'only_look', words: 'Only look', allows: 'Sees the pages, presses nothing, can change the own password' },
]

export const rightWords = (right: AccessRight): string => RIGHTS.find((r) => r.value === right)!.words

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
  admin_password_reset: (user) => `reset the password of ${user}`,
}

/** One action as a sentence for the bar at the bottom. */
export function actionSentence(row: ActionRow): string {
  if (!row.done && row.action === 'log_in') {
    const who = row.user_id ?? 'An unknown user ID'
    return row.details.includes('Locked until') ? `${who} is locked after 5 wrong tries` : `${who} could not log in`
  }
  const who = row.actor === 'person' ? (row.name ?? row.user_id ?? '') : whoWords(row)
  const done = row.done ? DONE[row.action]?.(row.subject ?? '') : undefined
  return done ? `${who} ${done}` : `${who}: ${row.title}`
}

/** Why the log in page is there without the person having pressed Log out. */
export const ENDED: Record<EndReason, string> = {
  idle: 'You were logged out after 12 hours without use.',
  by_admin: 'An admin changed your user or logged you out.',
  password_changed: 'Your password was changed somewhere else.',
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
