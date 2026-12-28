// Sets one kind of trade file up: the account, the folder, the segments and the columns. It can be saved only after a test
// read of exactly what is filled in.
import { useId, useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { FileTextIcon, FolderIcon, SlidersHorizontalIcon } from 'lucide-react'
import { AppButton } from '@/components/app/button'
import { AppDialog } from '@/components/app/dialog'
import { TextField } from '@/components/app/fields'
import { Refusal } from '@/components/app/note'
import { Checkbox } from '@/components/ui/checkbox'
import { FieldError, FieldLegend, FieldSet } from '@/components/ui/field'
import { useSubmit } from '@/hooks/use-submit'
import { useToday } from '@/hooks/use-today'
import { engine, EngineError } from '@/lib/engine/api'
import { useCanSave } from '@/lib/engine/live'
import { folderQuery } from '@/lib/engine/queries'
import type { Columns, FileKind, Segment, SegmentLook, SourceDraft, SourceView, TestRead } from '@/lib/engine/types'
import { SEGMENTS, segmentWords } from '@/lib/engine/words'
import { toastFailure } from '@/lib/toast'
import { useChosenMaster } from './chosen'
import { changedSegments } from './columns'
import { ColumnsDialog } from './ColumnsDialog'
import { TestReadDialog } from './TestReadDialog'
import { kindWords, lookWords } from './words'

/** XTS has no sample file of BSE cash; the folder does not have to be known to say so. */
const hasNoSample = (kind: FileKind, segment: Segment, look: SegmentLook | undefined) =>
  look ? !look.has_sample : kind === 'xts' && segment === 'bse_cash'

function SegmentBox({ kind, segment, look, isLooking, checked, onChange }: { kind: FileKind; segment: Segment; look?: SegmentLook; isLooking: boolean; checked: boolean; onChange: (on: boolean) => void }) {
  const id = useId()
  const today = useToday()
  const off = hasNoSample(kind, segment, look)
  const about = off ? 'Not yet: a sample file is needed' : isLooking ? 'Looking in the folder…' : lookWords(look, today)
  return (
    <label htmlFor={id} className="flex items-start gap-2.5 rounded-lg border px-2.5 py-2 has-data-checked:border-primary has-data-checked:bg-primary/10 has-data-disabled:opacity-60">
      <Checkbox id={id} checked={checked && !off} disabled={off} onCheckedChange={onChange} className="mt-0.5" />
      <span className="grid min-w-0">
        <span className="font-medium">{segmentWords(segment)}</span>
        <span className="text-2xs break-words text-muted-foreground">{about}</span>
      </span>
    </label>
  )
}

export function SourceDialog({ kind, source, onClose }: { kind: FileKind; source?: SourceView; onClose: () => void }) {
  const master = useChosenMaster()
  const today = useToday()
  const canSave = useCanSave()
  // The values the dialog opened with: a change by someone else meanwhile is refused by the engine, never written over.
  const [version] = useState(source?.version ?? null)
  const [account, setAccount] = useState(source?.account ?? '')
  const [countFrom, setCountFrom] = useState(source?.count_from ?? today)
  const [folder, setFolder] = useState(source?.folder ?? '')
  /** The folder that is looked at: set when the person has finished typing it. */
  const [looked, setLooked] = useState(folder)
  const [ticked, setTicked] = useState<Segment[] | null>(source?.chosen ?? null)
  const [columns, setColumns] = useState<Columns>(source?.changed_columns ?? {})
  const [step, setStep] = useState<'form' | 'columns' | 'read'>('form')
  const [read, setRead] = useState<{ of: string; result: TestRead } | null>(null)
  const reading = useSubmit()
  const saving = useSubmit()
  const looks = useQuery(folderQuery(master, kind, looked))
  const name = `${kindWords(kind)} files`

  const lookOf = (segment: Segment) => looks.data?.find((look) => look.segment === segment)
  // Until the person ticks something, the segments that have a file are ticked.
  const chosen = ticked ?? SEGMENTS.map((s) => s.value).filter((segment) => lookOf(segment)?.day)
  const draftWith = (its: Columns): SourceDraft => ({ kind, account, folder, count_from: countFrom, segments: chosen, columns: its, version })
  const draft = draftWith(columns)
  const isTested = read?.of === JSON.stringify(draft) && read.result.can_save
  const canChange = looks.data?.filter((look) => look.has_sample && (chosen.includes(look.segment) || look.day)) ?? []

  const testRead = async (its: Columns) => {
    const asked = draftWith(its)
    setColumns(its)
    saving.clear()
    const done = await reading.run(async () => setRead({ of: JSON.stringify(asked), result: await engine.testReadSource(master, asked) }))
    // What is wrong with the other fields stands beside them, in the form.
    setStep((now) => (done ? 'read' : now))
  }
  const save = async () => {
    if (!isTested || !canSave) return
    if (await saving.run(() => engine.saveSource(master, draft))) onClose()
    // Why it was refused stands beside the fields.
    else setStep('form')
  }
  const choose = async () => {
    try {
      const picked = await engine.chooseMasterFolder(folder)
      if (picked === null) return
      setFolder(picked)
      setLooked(picked)
    } catch (e) {
      toastFailure('The folder window did not open', e)
    }
  }

  const { account: wrongAccount, count_from: wrongDay, folder: wrongFolder, segments: wrongSegments, columns: wrongColumns } = { ...reading.fields, ...saving.fields }
  const folderProblem = looks.error instanceof EngineError ? looks.error.problem.fields?.folder : undefined
  const isElsewhere = [wrongAccount, wrongDay, wrongFolder, wrongSegments].some(Boolean)

  if (step === 'read' && read) {
    return (
      <TestReadDialog
        reads={[read.result]}
        busy={saving.busy}
        onBack={() => setStep('form')}
        action={
          <AppButton kind="primary" busy={saving.busy} disabled={!isTested || !canSave} onClick={() => void save()}>
            Save and start reading
          </AppButton>
        }
      />
    )
  }
  if (step === 'columns' && canChange.length > 0 && !isElsewhere) {
    return (
      <ColumnsDialog
        kind={kind}
        looks={canChange}
        columns={columns}
        busy={reading.busy}
        error={wrongColumns}
        refusal={reading.refusal}
        onTestRead={(its) => void testRead(its)}
        onClose={() => {
          reading.clear()
          setStep('form')
        }}
      />
    )
  }
  const changed = changedSegments(columns)
  const isBusy = reading.busy || saving.busy
  return (
    <AppDialog
      title={name}
      about="Where the files are, and which account is the master."
      width={640}
      busy={isBusy}
      onClose={onClose}
      onSubmit={() => canSave && void testRead(columns)}
      buttons={
        <>
          {!isTested && <span className="mr-auto self-center text-2xs text-muted-foreground">Save is possible after a test read</span>}
          <AppButton kind="quiet" disabled={isBusy} onClick={onClose}>
            Cancel
          </AppButton>
          <AppButton busy={saving.busy} disabled={!isTested || !canSave || reading.busy} onClick={() => void save()}>
            Save
          </AppButton>
          <AppButton type="submit" kind="primary" busy={reading.busy} disabled={!canSave || saving.busy}>
            <FileTextIcon />
            Test read
          </AppButton>
        </>
      }
    >
      <Refusal error={reading.refusal} title="The test read was not done" />
      <Refusal error={saving.refusal} title="The files were not saved" />
      <div className="grid grid-cols-2 items-start gap-3">
        <TextField label="Account code of the master" value={account} onChange={setAccount} hint={`As written in the ${name}`} error={wrongAccount} autoFocus />
        <TextField label="Count from" type="date" max={today} value={countFrom} onChange={(day) => day && setCountFrom(day)} hint="Earlier, when the master holds older positions" error={wrongDay} />
      </div>
      <div className="grid grid-cols-[minmax(0,1fr)_auto] items-start gap-2">
        <TextField
          label="Folder"
          value={folder}
          onChange={setFolder}
          onBlur={() => setLooked(folder)}
          hint="The folder that holds the folders of each segment"
          error={wrongFolder ?? (looked === folder ? folderProblem : undefined)}
        />
        <AppButton className="mt-[23px] h-9" onClick={() => void choose()}>
          <FolderIcon />
          Choose
        </AppButton>
      </div>
      <FieldSet className="gap-0">
        <FieldLegend variant="label" className="mb-[5px]">
          Segments
        </FieldLegend>
        <div className="grid grid-cols-2 gap-2">
          {SEGMENTS.map(({ value }) => (
            <SegmentBox
              key={value}
              kind={kind}
              segment={value}
              look={lookOf(value)}
              isLooking={looks.isFetching && !looks.data}
              checked={chosen.includes(value)}
              onChange={(on) => setTicked(on ? [...chosen, value] : chosen.filter((segment) => segment !== value))}
            />
          ))}
        </div>
        {wrongSegments && <FieldError className="mt-1 text-2xs">{wrongSegments}</FieldError>}
      </FieldSet>
      <div className="flex items-center justify-between gap-2.5 rounded-lg border px-3 py-2">
        <div>
          <span className="font-medium">Columns</span>
          <div className="text-2xs text-muted-foreground">
            {changed.length > 0
              ? `Changed for ${changed.map(segmentWords).join(', ')}`
              : `The usual ones for ${name}. Change them only when a test read fails`}
          </div>
          {wrongColumns && <FieldError className="text-2xs">{wrongColumns}</FieldError>}
        </div>
        <AppButton size="small" disabled={canChange.length === 0 || isBusy} onClick={() => setStep('columns')}>
          <SlidersHorizontalIcon />
          Change columns
        </AppButton>
      </div>
    </AppDialog>
  )
}
