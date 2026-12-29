// The sentences about backups, in Settings and on the first page of a new PC.
import type { Backup, BackupReason, Backups } from '@/lib/engine/daily'
import { count, fmtDate, fmtDayTime, fmtTime, fmtWhen } from '@/lib/format'

const REASON: Record<BackupReason, string> = {
  daily: 'Daily',
  by_hand: 'By hand',
  before_update: 'Before an update',
  before_restore: 'Before a restore',
}

export const reasonWords = ({ reason, app_version }: Pick<Backup, 'reason' | 'app_version'>): string =>
  // The new version makes the backup, before it changes the tables of the old one.
  reason === 'before_update' ? `Before the update to ${app_version}` : REASON[reason]

/** `Mon 28 Dec 2026, 16:00:41 IST`: with the year, since a backup may be an old one. */
export const madeWords = ({ made_at }: Pick<Backup, 'made_at'>): string => `${fmtDate(made_at)}, ${fmtTime(made_at)} IST`

export const contentWords = ({ rows, tables }: Pick<Backup, 'rows' | 'tables'>): string => `${count(rows, 'row')} in ${count(tables, 'table')}`

/** `Version 0.8.0, 5 users, 5 clients, master trades until 24 Dec, 15:29:01 IST.` */
export function holdsWords(backup: Backup): string {
  const trades = backup.last_trade_at ? `master trades until ${fmtWhen(backup.last_trade_at, '')}` : 'no master trades yet'
  return `Version ${backup.app_version}, ${count(backup.users, 'user')}, ${count(backup.clients, 'client')}, ${trades}.`
}

/** Under the second folder. */
export function secondWords({ second_folder, second }: Pick<Backups, 'second_folder' | 'second'>, today: string): string {
  if (!second_folder) return 'If the main PC breaks, its backups are gone too'
  switch (second.state) {
    case 'unknown':
      return 'Not asked yet since the start of the app'
    case 'reachable':
      return second.free ? `Reachable, ${second.free} free` : 'Reachable'
    case 'away':
      return `Not reachable since ${fmtWhen(second.since, today)}`
  }
}

export type BackupProblem = { about: 'backup' | 'second'; tone: 'warning' | 'bad'; title: string; text: string }

/** What a person has to look at. A backup that is not made comes before a folder that is away. */
export function backupProblem(view: Pick<Backups, 'failed' | 'is_late' | 'second' | 'second_folder' | 'last_good_at'>, today: string): BackupProblem | null {
  if (view.failed) {
    return {
      about: 'backup',
      tone: view.is_late ? 'bad' : 'warning',
      title: `The backup of ${fmtWhen(view.failed.at, today)} was not made`,
      text: `${view.failed.problem.replace(/\.$/, '')}. ${view.failed.tries_again ? 'The app tries again every hour.' : 'Press Try now to make it.'}`,
    }
  }
  if (view.is_late) {
    return {
      about: 'backup',
      tone: 'bad',
      title: view.last_good_at ? `The last backup is of ${fmtWhen(view.last_good_at, today)}` : 'There is no backup yet',
      text: 'There should be one every day. Was the PC off at that time?',
    }
  }
  if (view.second_folder && view.second.state === 'away') {
    const text = `The backups are made and good, but only on the main PC. The app tries again every hour. Check whether ${view.second_folder} can be opened from the main PC.`
    return { about: 'second', tone: 'warning', title: `The second folder cannot be reached since ${fmtWhen(view.second.since, today)}`, text }
  }
  return null
}

/** The mark on the Dashboard: the newest good backup, or in a few words what needs a person. */
export function backupMark(view: Backups | undefined, today: string): { tone: 'ok' | 'warning' | 'neutral'; words: string } {
  if (!view) return { tone: 'neutral', words: 'Not known' }
  const last = view.last_good_at
  const problem = backupProblem(view, today)
  if (problem?.about === 'second') return { tone: 'warning', words: 'Only on the main PC' }
  if (problem) return { tone: 'warning', words: view.failed ? 'Not made' : last ? `Late, last ${fmtShortDate(last)}` : 'None yet' }
  return last ? { tone: 'ok', words: fmtWhen(last, today) } : { tone: 'neutral', words: 'None yet' }
}

/** `26 Dec` */
const fmtShortDate = (at: string): string => fmtDayTime(at).split(',')[0] ?? ''
