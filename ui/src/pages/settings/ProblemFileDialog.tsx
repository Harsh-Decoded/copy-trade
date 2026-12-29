// The problem file: what a person sends to someone who helps. The engine makes it and searches it before it is saved.
import { useState } from 'react'
import { DownloadIcon } from 'lucide-react'
import { AppButton } from '@/components/app/button'
import { AppDialog } from '@/components/app/dialog'
import { SelectField, TextArea } from '@/components/app/fields'
import { Note, Refusal } from '@/components/app/note'
import { useSubmit } from '@/hooks/use-submit'
import { daily, type LogsOf } from '@/lib/engine/daily'
import { toastDone } from '@/lib/toast'

const LOGS_OF: { value: LogsOf; words: string }[] = [
  { value: 'today', words: 'Today' },
  { value: 'three_days', words: 'The last 3 days' },
  { value: 'fourteen_days', words: 'The last 14 days' },
]

const IN_THE_FILE = ['App log and database log of these days', 'Version, settings, state of each connection', 'The latest actions and problems', 'Your words above']
const NEVER_IN_THE_FILE = ['XTS keys and passwords', 'Client names and codes: Client 1, Client 2', 'Addresses of the broker’s servers']

function Points({ title, points }: { title: string; points: string[] }) {
  return (
    <section>
      <h3 className="font-medium">{title}</h3>
      <ul className="list-disc pl-5">
        {points.map((point) => (
          <li key={point}>{point}</li>
        ))}
      </ul>
    </section>
  )
}

export function ProblemFileDialog({ onClose }: { onClose: () => void }) {
  const [words, setWords] = useState('')
  const [logsOf, setLogsOf] = useState<LogsOf>('three_days')
  const { busy, refusal, fields, run } = useSubmit()
  const save = async () => {
    let name: string | null = null
    const worked = await run(async () => {
      name = await daily.saveProblemFile({ words, logs_of: logsOf })
    })
    // The file window was closed: the words stay for another try.
    if (!worked || !name) return
    toastDone(`Saved ${name}`, 'Send it yourself to the person who helps you.')
    onClose()
  }
  return (
    <AppDialog
      title="Save a problem file"
      about="For the person who helps you. You save it and send it yourself."
      width={640}
      busy={busy}
      onClose={onClose}
      onSubmit={() => void save()}
      buttons={
        <>
          <AppButton disabled={busy} onClick={onClose}>
            Cancel
          </AppButton>
          <AppButton type="submit" kind="primary" busy={busy}>
            <DownloadIcon />
            Save as
          </AppButton>
        </>
      }
    >
      <TextArea label="What happened? In your own words" value={words} onChange={setWords} error={fields.words} disabled={busy} maxLength={5000} />
      <div className="w-60">
        <SelectField label="Logs of" value={logsOf} onChange={setLogsOf} choices={LOGS_OF} error={fields.logs_of} disabled={busy} />
      </div>
      <div className="grid grid-cols-2 gap-4">
        <Points title="In the file" points={IN_THE_FILE} />
        <Points title="Never in the file" points={NEVER_IN_THE_FILE} />
      </div>
      <Note tone="info" title="Checked before it is saved">
        The app searches the finished file for every key and code it knows. If it finds one, the file is not saved.
      </Note>
      <Refusal error={refusal} title="No file was saved" />
    </AppDialog>
  )
}
