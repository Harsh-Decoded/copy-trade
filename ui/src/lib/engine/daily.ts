// The daily work of the app (part 9): the types of the engine's answers, the commands, and what the pages read.
import { queryOptions } from '@tanstack/react-query'
import { call, saveFile, shell } from './api'
import type { About, Dashboard } from './types'

export type EndOfDay = {
  report_is_on: boolean
  /** Indian time, `16:00`. */
  report_at: string
  report_folder: string | null
  usual_folder: string
  next_report: string | null
  keep_files_days: number
  /** Null when a folder does not answer. */
  files: { logs: number; reports: number; bytes: number; oldest: string | null } | null
  version: number
}

export type EndOfDayDraft = {
  report_is_on: boolean
  report_at: string
  report_folder: string
  keep_files_days: string
  version: number
}

export type VersionChanges = {
  /** Null for what comes with the next version. */
  version: string | null
  day: string | null
  groups: { title: string; points: string[] }[]
}

export type ThisPc = {
  windows_user: string
  /** Null in a copy that runs from the source code. */
  starts_with_windows: boolean | null
  about: About
  database: { tables: number; bytes: number } | null
  free_disk: Dashboard['free_disk']
  changes: VersionChanges[]
}

export type LogsOf = 'today' | 'three_days' | 'fourteen_days'

export type ProblemDraft = { words: string; logs_of: LogsOf }

export type BackupReason = 'daily' | 'by_hand' | 'before_update' | 'before_restore'

export type Backup = {
  name: string
  made_at: string
  reason: BackupReason
  app_version: string
  bytes: number
  tables: number
  rows: number
  users: number
  clients: number
  last_trade_at: string | null
  /** Null while there is no second folder or it does not answer. */
  in_second_folder: boolean | null
}

export type SecondFolder =
  | { state: 'unknown' }
  | { state: 'reachable'; free: string | null }
  | { state: 'away'; since: string; problem: string }

export type Backups = {
  every_day_at: string
  kept: number
  folder: string
  second_folder: string | null
  second: SecondFolder
  doing: 'backup' | 'restore' | null
  /** `tries_again`: the app makes the next try by itself. */
  failed: { at: string; problem: string; tries_again: boolean } | null
  is_late: boolean
  /** The newest backup of a right clock. */
  last_good_at: string | null
  /** Why no backup can be restored now. */
  not_now: string | null
  /** Newest first, each one loaded and counted. */
  backups: Backup[]
  last_restore: { at: string; backup_made_at: string; on_new_pc: boolean } | null
  version: number
}

export const daily = {
  endOfDay: () => call<EndOfDay>('end_of_day'),
  saveEndOfDay: (draft: EndOfDayDraft) => call<EndOfDay>('end_of_day_save', { draft }),
  thisPc: () => shell<ThisPc>('this_pc'),
  startWithWindows: (on: boolean) => shell<void>('start_with_windows', { on }),
  /** Gives the name of the file, or null when the file window was closed. */
  saveProblemFile: (draft: ProblemDraft) => saveFile({ what: 'problem_file', draft }),
  backups: () => call<Backups>('backups'),
  backUpNow: () => call<Backups>('back_up_now'),
  saveSecondFolder: (folder: string, version: number) => call<Backups>('second_folder_save', { folder, version }),
  trySecondFolder: () => call<Backups>('second_folder_try'),
  /** The engine starts again when this is done, so the window goes to the log in page. */
  restore: (name: string, password: string) => shell<void>('backup_restore', { name, password }),
  /** The three of a new PC, where nobody can log in yet. */
  chooseBackup: () => shell<string | null>('new_pc_choose_backup'),
  lookAtBackup: (file: string) => shell<Backup>('new_pc_look', { file }),
  restoreOnNewPc: (file: string, oldAppIsClosed: boolean) => shell<void>('new_pc_restore', { file, oldAppIsClosed }),
}

export const endOfDayQuery = queryOptions({ queryKey: ['daily', 'end-of-day'], queryFn: daily.endOfDay })
export const thisPcQuery = queryOptions({ queryKey: ['daily', 'this-pc'], queryFn: daily.thisPc })
/** What is in a backup file on a new PC. Nothing is kept: the file may be another one the next time. */
export const backupFileQuery = (file: string) =>
  queryOptions({ queryKey: ['daily', 'backup-file', file], queryFn: () => daily.lookAtBackup(file), enabled: file !== '', gcTime: 0 })
export const backupsQuery = queryOptions({ queryKey: ['daily', 'backups'], queryFn: daily.backups })
