// Which column of a file holds which value, beside what stands there in the file's last line.
import { useState } from 'react'
import { FileTextIcon } from 'lucide-react'
import { AppButton } from '@/components/app/button'
import { AppDialog } from '@/components/app/dialog'
import { Refusal } from '@/components/app/note'
import { Panel } from '@/components/app/page'
import { ChoicePicker } from '@/components/app/pickers'
import { DataTable, type Column } from '@/components/app/table'
import { Input } from '@/components/ui/input'
import type { Columns, FileKind, Segment, SegmentLook } from '@/lib/engine/types'
import { columnOf, layoutsOf, typedErrors, typedFrom, withTyped, type Typed } from './columns'
import { Num } from '@/components/app/numbers'
import { cellWords, kindWords } from './words'

type Value = SegmentLook['values'][number]

export function ColumnsDialog({
  kind,
  looks,
  columns,
  busy,
  error,
  refusal,
  onTestRead,
  onClose,
}: {
  kind: FileKind
  /** The segments whose columns can be changed. */
  looks: SegmentLook[]
  columns: Columns
  busy: boolean
  /** What the engine says about the columns. */
  error?: string
  refusal: unknown
  onTestRead: (columns: Columns) => void
  onClose: () => void
}) {
  const [segment, setSegment] = useState<Segment>(looks[0]!.segment)
  // What was typed for one segment stays while the person looks at another.
  const [typedOf, setTypedOf] = useState<Partial<Record<Segment, Typed>>>({})
  const look = looks.find((one) => one.segment === segment) ?? looks[0]!
  const typed = typedOf[look.segment] ?? typedFrom(look, layoutsOf(look, columns))
  const type = (next: Typed) => setTypedOf({ ...typedOf, [look.segment]: next })
  const errors = typedErrors(look, typed)
  const isSound = looks.every((one) => {
    const its = typedOf[one.segment]
    return !its || Object.keys(typedErrors(one, its)).length === 0
  })
  const read = () => {
    if (!isSound || busy) return
    onTestRead(looks.reduce((all, one) => (typedOf[one.segment] ? withTyped(all, one, typedOf[one.segment]!) : all), columns))
  }
  const table: Column<Value>[] = [
    { id: 'value', head: 'Value', width: '32%', cell: (v) => <span className="font-medium">{v.name}</span> },
    {
      id: 'column',
      head: 'Column',
      width: '18%',
      cell: (v) => (
        <Input
          aria-label={v.name}
          aria-invalid={errors[v.value] ? true : undefined}
          title={errors[v.value]}
          inputMode="numeric"
          value={typed[v.value] ?? ''}
          onChange={(e) => type({ ...typed, [v.value]: e.target.value })}
          className="h-[26px] w-[52px] border-input text-xs md:text-xs"
        />
      ),
    },
    {
      id: 'cell',
      head: 'In the last line of the file',
      cell: (v) => {
        if (errors[v.value]) return <span className="text-destructive">{errors[v.value]}</span>
        const column = columnOf(typed[v.value])
        return <Num>{look.cells.length === 0 || column === null ? '' : cellWords(kind, v.value, look.cells[column])}</Num>
      },
    },
  ]
  return (
    <AppDialog
      title={`Columns: ${kindWords(kind)} files, ${look.name}`}
      about="The number says which column of the file holds each value. The first column is 1."
      width={640}
      busy={busy}
      onClose={onClose}
      onSubmit={read}
      buttons={
        <>
          <AppButton kind="quiet" className="mr-auto" disabled={busy} onClick={() => type(typedFrom(look, look.layouts))}>
            Back to the usual columns
          </AppButton>
          <AppButton kind="quiet" disabled={busy} onClick={onClose}>
            Cancel
          </AppButton>
          <AppButton type="submit" kind="primary" busy={busy} disabled={!isSound}>
            <FileTextIcon />
            Test read
          </AppButton>
        </>
      }
    >
      <Refusal error={error ? new Error(error) : refusal} title="The test read was not done" />
      {looks.length > 1 && (
        <div>
          <ChoicePicker label="Segment" value={look.segment} onChange={(v) => setSegment(v as Segment)} choices={looks.map((one) => ({ value: one.segment, words: one.name }))} />
        </div>
      )}
      <Panel aria-label="Columns">
        <DataTable label={`Columns of ${look.name}`} columns={table} rows={look.values} rowKey={(v) => v.value} minWidth={480} />
      </Panel>
    </AppDialog>
  )
}
