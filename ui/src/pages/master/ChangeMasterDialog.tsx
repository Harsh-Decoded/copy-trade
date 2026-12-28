// Another account becomes the master (rule 16).
import { useState } from 'react'
import { FileTextIcon } from 'lucide-react'
import { AppButton } from '@/components/app/button'
import { AppDialog } from '@/components/app/dialog'
import { TextField } from '@/components/app/fields'
import { Banner, Refusal } from '@/components/app/note'
import { useSubmit } from '@/hooks/use-submit'
import { useToday } from '@/hooks/use-today'
import { engine } from '@/lib/engine/api'
import { useCanSave } from '@/lib/engine/live'
import type { MasterChange, MasterView, TestRead } from '@/lib/engine/types'
import { TestReadDialog } from './TestReadDialog'
import { changeWords, kindWords } from './words'

export function ChangeMasterDialog({ master, onClose }: { master: MasterView; onClose: () => void }) {
  const today = useToday()
  const canSave = useCanSave()
  // What the person saw when the dialog opened.
  const [sources] = useState(master.sources)
  const [accounts, setAccounts] = useState<MasterChange['accounts']>({})
  const [countFrom, setCountFrom] = useState(today)
  const [reads, setReads] = useState<TestRead[] | null>(null)
  const { busy, refusal, fields, run } = useSubmit()
  const change: MasterChange = {
    accounts,
    count_from: countFrom,
    versions: Object.fromEntries(sources.map((source) => [source.kind, source.version])),
  }
  const { lines, button } = changeWords(sources, accounts)
  const canPress = canSave && master.can_change_master && lines.length > 0
  const testRead = () => run(async () => setReads(await engine.testReadChange(master.id, change)))
  const save = async () => {
    if (!canPress) return
    if (await run(() => engine.changeMaster(master.id, change))) onClose()
    // Why it was refused stands beside the fields.
    else setReads(null)
  }
  const go = (
    <AppButton kind="primary" busy={busy} disabled={!canPress} onClick={() => void save()}>
      {button}
    </AppButton>
  )
  if (reads) return <TestReadDialog reads={reads} busy={busy} onBack={() => setReads(null)} action={go} />
  return (
    <AppDialog
      title="Change the master"
      about="Another account becomes the one whose trades are mirrored."
      width={640}
      busy={busy}
      onClose={onClose}
      // Enter only reads: the change itself is a press on its button.
      onSubmit={() => canPress && void testRead()}
      buttons={
        <>
          <AppButton kind="quiet" disabled={busy} onClick={onClose}>
            Cancel
          </AppButton>
          <AppButton type="submit" disabled={busy || !canPress}>
            <FileTextIcon />
            Test read
          </AppButton>
          {go}
        </>
      }
    >
      {master.can_change_master ? (
        <Banner tone="ok" title="The master can be changed now">
          Mirroring is stopped and no client holds a position.
        </Banner>
      ) : (
        <Banner tone="warning" title="The master cannot be changed now">
          Stop mirroring and close every client’s positions first.
        </Banner>
      )}
      <Refusal error={refusal} title="The master was not changed" />
      <div className="grid grid-cols-2 items-start gap-3">
        {sources.map(({ kind, account, is_on }, place) => (
          <TextField
            key={kind}
            label={`New account code, ${kindWords(kind)} files`}
            value={accounts[kind] ?? ''}
            onChange={(code) => setAccounts({ ...accounts, [kind]: code })}
            hint={`Now: ${account}${is_on ? '' : ', switched off'}.${sources.length > 1 && is_on ? ` Empty switches ${kindWords(kind)} files off` : ''}`}
            error={fields[`account_${kind}`]}
            autoFocus={place === 0}
          />
        ))}
        <TextField
          label="Count from"
          type="date"
          max={today}
          value={countFrom}
          onChange={(day) => day && setCountFrom(day)}
          hint="Earlier, when the new master holds older positions"
          error={fields.count_from}
        />
      </div>
      {lines.length > 0 && (
        <ul className="flex list-disc flex-col gap-1 pl-[18px]">
          {lines.map((line) => (
            <li key={line}>{line}</li>
          ))}
        </ul>
      )}
    </AppDialog>
  )
}
