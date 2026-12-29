// The sentences of the Settings page that depend on what the engine says.
import type { EndOfDay, EndOfDayDraft, VersionChanges } from '@/lib/engine/daily'
import { count, fmtDay, fmtHm, fmtShortDay, istDay } from '@/lib/format'
import { fileSize } from '@/lib/size'

export function nextReportWords(view: Pick<EndOfDay, 'next_report'>, today: string): string {
  if (!view.next_report) return 'The report is off. Make one by hand on the page Reports.'
  const day = istDay(view.next_report)
  const when = day === today ? 'today' : `on ${fmtShortDay(day, today)}`
  return `Next report: ${when} at ${fmtHm(view.next_report)} IST. If the PC is off then, it is made at the next start.`
}

export function filesWords(files: EndOfDay['files']): string {
  if (!files) return 'The folder of the reports does not answer, so its files cannot be counted now.'
  if (files.logs + files.reports === 0) return 'There are no such files yet.'
  const oldest = files.oldest ? ` The oldest is of ${fmtDay(files.oldest)}.` : ''
  return `Now ${count(files.logs, 'log file')} and ${count(files.reports, 'report file')}, ${fileSize(files.bytes)}.${oldest}`
}

export const draftOf = (view: EndOfDay): EndOfDayDraft => ({
  report_is_on: view.report_is_on,
  report_at: view.report_at,
  report_folder: view.report_folder ?? '',
  keep_files_days: String(view.keep_files_days),
  version: view.version,
})

export const isChanged = (draft: EndOfDayDraft, view: EndOfDay): boolean => JSON.stringify(draft) !== JSON.stringify(draftOf(view))

/** `Version 0.1.0, 28 Dec 2026`. */
export const versionTitle = ({ version, day }: VersionChanges): string =>
  version === null ? 'With the next version' : `Version ${version}${day ? `, ${fmtDay(day)}` : ''}`
