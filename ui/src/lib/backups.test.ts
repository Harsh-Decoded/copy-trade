import { describe, expect, it } from 'vitest'
import type { Backup, Backups } from '@/lib/engine/daily'
import { backupMark, backupProblem, contentWords, holdsWords, madeWords, reasonWords, secondWords } from './backups'

const TODAY = '2026-12-28'
const backup: Backup = {
  name: 'mirroring-backup-2026-12-28-160041.zip',
  made_at: '2026-12-28T10:30:41Z',
  reason: 'daily',
  app_version: '0.8.0',
  bytes: 4_600_000,
  tables: 31,
  rows: 48_212,
  users: 5,
  clients: 1,
  last_trade_at: '2026-12-28T09:59:01Z',
  in_second_folder: null,
}
const view: Backups = {
  every_day_at: '16:00',
  kept: 30,
  folder: 'C:\\data\\backups',
  second_folder: '\\\\OFFICE\\Backups',
  second: { state: 'reachable', free: '1.8 TB' },
  doing: null,
  failed: null,
  is_late: false,
  last_good_at: backup.made_at,
  not_now: null,
  backups: [backup],
  last_restore: null,
  version: 1,
}
const away: Backups['second'] = { state: 'away', since: '2026-12-26T10:30:00Z', problem: 'it does not answer' }

describe('one backup', () => {
  it('says why it was made and what it holds', () => {
    expect(reasonWords(backup)).toBe('Daily')
    expect(reasonWords({ reason: 'before_update', app_version: '0.9.0' })).toBe('Before the update to 0.9.0')
    expect(madeWords(backup)).toBe('Mon 28 Dec 2026, 16:00:41 IST')
    expect(contentWords(backup)).toBe('48,212 rows in 31 tables')
    expect(holdsWords(backup)).toBe('Version 0.8.0, 5 users, 1 client, master trades until 28 Dec, 15:29:01 IST.')
    expect(holdsWords({ ...backup, last_trade_at: null })).toContain('no master trades yet')
  })
})

describe('what needs a person', () => {
  it('is nothing while the backups are made and saved twice', () => {
    expect(backupProblem(view, TODAY)).toBeNull()
    expect(backupMark(view, TODAY)).toEqual({ tone: 'ok', words: '16:00:41 IST' })
  })
  it('is a second folder that is away', () => {
    const problem = backupProblem({ ...view, second: away }, TODAY)
    expect(problem).toMatchObject({ about: 'second', tone: 'warning', title: 'The second folder cannot be reached since 26 Dec, 16:00:00 IST' })
    expect(secondWords({ ...view, second: away }, TODAY)).toBe('Not reachable since 26 Dec, 16:00:00 IST')
    expect(backupMark({ ...view, second: away }, TODAY)).toEqual({ tone: 'warning', words: 'Only on the main PC' })
  })
  it('puts a backup that was not made before the second folder', () => {
    const failed = { at: '2026-12-28T10:30:00Z', problem: 'The disk is full.', tries_again: true }
    const problem = backupProblem({ ...view, second: away, failed }, TODAY)
    expect(problem).toMatchObject({ about: 'backup', tone: 'warning', text: 'The disk is full. The app tries again every hour.' })
    const byHand = backupProblem({ ...view, failed: { ...failed, tries_again: false } }, TODAY)
    expect(byHand?.text).toBe('The disk is full. Press Try now to make it.')
    expect(backupMark({ ...view, second: away, failed }, TODAY)).toEqual({ tone: 'warning', words: 'Not made' })
  })
  it('is two days without a backup', () => {
    expect(backupProblem({ ...view, is_late: true }, TODAY)?.title).toBe('The last backup is of 16:00:41 IST')
    expect(backupProblem({ ...view, is_late: true, last_good_at: null }, TODAY)?.title).toBe('There is no backup yet')
    const last_good_at = '2026-12-26T10:30:00Z'
    expect(backupMark({ ...view, is_late: true, last_good_at }, TODAY)).toEqual({ tone: 'warning', words: 'Late, last 26 Dec' })
    expect(backupMark({ ...view, is_late: true, last_good_at: null }, TODAY)).toEqual({ tone: 'warning', words: 'None yet' })
  })
  it('is not a missing second folder, which only its own line says', () => {
    expect(backupProblem({ ...view, second_folder: null, second: { state: 'unknown' } }, TODAY)).toBeNull()
    // Nobody waits for a folder that was just taken away.
    expect(backupProblem({ ...view, second_folder: null, second: away }, TODAY)).toBeNull()
    expect(secondWords({ second_folder: null, second: { state: 'unknown' } }, TODAY)).toBe('If the main PC breaks, its backups are gone too')
  })
})
