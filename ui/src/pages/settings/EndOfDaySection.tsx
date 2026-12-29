// Settings, End of day: the report by itself, and how long the app keeps its own files.
import { useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { AppButton } from '@/components/app/button'
import { TextField } from '@/components/app/fields'
import { FolderField } from '@/components/app/folder-field'
import { LeaveGuard } from '@/components/app/leave-guard'
import { Note, Refusal } from '@/components/app/note'
import { Loading } from '@/components/app/page'
import { Switch } from '@/components/ui/switch'
import { useSubmit } from '@/hooks/use-submit'
import { useToday } from '@/hooks/use-today'
import { daily, endOfDayQuery, type EndOfDay, type EndOfDayDraft } from '@/lib/engine/daily'
import { useCanSave, useMe } from '@/lib/engine/live'
import { HeadButtons, Hint, SettingsPart } from './parts'
import { draftOf, filesWords, isChanged, nextReportWords } from './words'

export function EndOfDaySection() {
  const view = useQuery(endOfDayQuery)
  // What is known stays when a later look fails.
  if (!view.data) return view.error ? <div className="p-4"><Refusal error={view.error} title="The settings could not be read" onRetry={() => void view.refetch()} /></div> : <Loading />
  // A newer version saved by someone else starts the form again.
  return <Form key={view.data.version} view={view.data} />
}

function Form({ view }: { view: EndOfDay }) {
  const queries = useQueryClient()
  const today = useToday()
  const maySet = useMe().may.includes('change_settings')
  const canSave = useCanSave()
  const [draft, setDraft] = useState(() => draftOf(view))
  const { busy, refusal, fields, run, clear } = useSubmit()
  const change = (part: Partial<EndOfDayDraft>) => setDraft((now) => ({ ...now, ...part }))
  const changed = isChanged(draft, view)
  const save = () =>
    void run(async () => queries.setQueryData(endOfDayQuery.queryKey, await daily.saveEndOfDay(draft)))
  const undo = () => {
    setDraft(draftOf(view))
    clear()
  }
  const off = !maySet || busy
  return (
    <>
      <LeaveGuard when={changed} />
      {maySet && (
        <HeadButtons>
          <AppButton disabled={!changed || busy} onClick={undo}>
            Undo changes
          </AppButton>
          <AppButton kind="primary" busy={busy} disabled={!changed || !canSave} onClick={save}>
            Save
          </AppButton>
        </HeadButtons>
      )}
      {refusal ? (
        <div className="px-[18px] pt-4">
          <Refusal error={refusal} title="Nothing was changed" />
        </div>
      ) : null}
      <SettingsPart title="End-of-day report" about="On every trading day. Not on a holiday.">
        <label className="flex min-h-7 items-center gap-2">
          <Switch checked={draft.report_is_on} disabled={off} onCheckedChange={(on) => change({ report_is_on: on })} aria-label="End-of-day report" />
          {draft.report_is_on ? 'On' : 'Off'}
        </label>
        <div className="grid grid-cols-[180px_minmax(0,1fr)] gap-x-3.5 gap-y-2.5">
          <TextField
            label="Time (IST)"
            value={draft.report_at}
            onChange={(report_at) => change({ report_at })}
            hint="15:45 to 23:30"
            error={fields.report_at}
            disabled={off}
          />
          <FolderField
            label="Folder for the Excel file"
            value={draft.report_folder}
            onChange={(report_folder) => change({ report_folder })}
            placeholder={view.usual_folder}
            hint="The report is always in the app too, on the page Reports"
            error={fields.report_folder}
            disabled={off}
          />
        </div>
        <Hint>{nextReportWords(view, today)}</Hint>
      </SettingsPart>
      <SettingsPart title="Old files" about="The app deletes only files that it made itself.">
        <div className="grid grid-cols-[180px_minmax(0,1fr)] gap-x-3.5 gap-y-2.5">
          <TextField
            label="Delete after (days)"
            inputMode="numeric"
            value={draft.keep_files_days}
            onChange={(keep_files_days) => change({ keep_files_days })}
            hint="30 to 3650"
            error={fields.keep_files_days}
            disabled={off}
          />
          <div className="pt-6">
            <Hint>App logs, database logs and the Excel files of the reports.</Hint>
            <Hint>{filesWords(view.files)}</Hint>
          </div>
        </div>
        <Note tone="info" title="Never deleted">
          Orders, trades, positions, the reports in the app and the record of actions.
        </Note>
      </SettingsPart>
    </>
  )
}
