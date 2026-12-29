import { describe, expect, it } from 'vitest'
import type { EndOfDay } from '@/lib/engine/daily'
import { draftOf, filesWords, isChanged, nextReportWords, versionTitle } from './words'

const view: EndOfDay = {
  report_is_on: true,
  report_at: '16:00',
  report_folder: null,
  usual_folder: 'D:\\data\\reports',
  next_report: '2026-12-28T10:30:00Z',
  keep_files_days: 365,
  files: { logs: 56, reports: 1, bytes: 61_000_000, oldest: '2026-11-03' },
  version: 1,
}

describe('the end of day', () => {
  it('says when the next report comes', () => {
    expect(nextReportWords(view, '2026-12-28')).toBe('Next report: today at 16:00 IST. If the PC is off then, it is made at the next start.')
    expect(nextReportWords(view, '2026-12-26')).toContain('on Mon 28 Dec at 16:00 IST')
    expect(nextReportWords({ next_report: null }, '2026-12-28')).toContain('The report is off')
  })
  it('counts the files of the app', () => {
    expect(filesWords(view.files)).toBe('Now 56 log files and 1 report file, 61 MB. The oldest is of 3 Nov 2026.')
    expect(filesWords(null)).toContain('does not answer')
    expect(filesWords({ logs: 0, reports: 0, bytes: 0, oldest: null })).toBe('There are no such files yet.')
  })
  it('knows whether something was changed', () => {
    const draft = draftOf(view)
    expect(isChanged(draft, view)).toBe(false)
    expect(isChanged({ ...draft, keep_files_days: '90' }, view)).toBe(true)
  })
})

it('names the versions', () => {
  expect(versionTitle({ version: '0.1.0', day: '2026-12-28', groups: [] })).toBe('Version 0.1.0, 28 Dec 2026')
  expect(versionTitle({ version: null, day: null, groups: [] })).toBe('With the next version')
})
