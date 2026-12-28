// What a test read found, before anything is saved: compare it with the dealer software.
import { useState, type ReactNode } from 'react'
import { AppButton } from '@/components/app/button'
import { AppDialog } from '@/components/app/dialog'
import { Banner } from '@/components/app/note'
import { Panel } from '@/components/app/page'
import { DataTable, type Column } from '@/components/app/table'
import type { TestRead } from '@/lib/engine/types'
import { count, fmtShortDay, istDay } from '@/lib/format'
import { Num, Signed, Units } from '@/components/app/numbers'
import { kindWords, readFrom, readSummary } from './words'

type SegmentRead = TestRead['segments'][number]
type Held = TestRead['positions'][number]

const segmentColumns = (today: string): Column<SegmentRead>[] => [
  {
    id: 'segment',
    head: 'Segment',
    cell: (s) => (
      <>
        {s.name}
        {s.day && s.day !== today && <span className="text-muted-foreground"> · {fmtShortDay(s.day, today)}</span>}
      </>
    ),
  },
  { id: 'lines', head: 'Lines', right: true, cell: (s) => <Units n={s.lines} /> },
  { id: 'trades', head: 'Trades of the master', right: true, cell: (s) => <Units n={s.trades} /> },
  { id: 'not_read', head: 'Not read', right: true, cell: (s) => <Num className={s.not_read > 0 ? 'text-warning' : ''}>{s.not_read.toLocaleString('en-IN')}</Num> },
  {
    id: 'times',
    head: 'First and last trade (IST)',
    cell: (s) => (s.problem ? <span className="text-destructive">{s.problem}</span> : s.first && <Num>{`${s.first} to ${s.last}`}</Num>),
  },
]

const HELD: Column<Held>[] = [
  { id: 'contract', head: 'Contract', cell: (p) => p.contract },
  { id: 'bought', head: 'Bought', right: true, cell: (p) => <Units n={p.bought} /> },
  { id: 'sold', head: 'Sold', right: true, cell: (p) => <Units n={p.sold} /> },
  { id: 'net', head: 'Net', right: true, cell: (p) => <Signed n={p.net} /> },
]
const MOST_HELD = 8

const unread = (read: TestRead): number => read.segments.reduce((sum, s) => sum + s.not_read, 0)

function OneRead({ read }: { read: TestRead }) {
  const { tone, title, text } = readSummary(read)
  const more = read.positions.length - MOST_HELD
  return (
    <>
      <Banner tone={tone} title={title}>
        {text}
      </Banner>
      <Panel aria-label={`Segments of the ${kindWords(read.kind)} files`}>
        <DataTable label={`Test read of the ${kindWords(read.kind)} files`} columns={segmentColumns(istDay(read.at))} rows={read.segments} rowKey={(s) => s.segment} minWidth={500} />
      </Panel>
      {read.positions.length > 0 && (
        <Panel aria-label="What the master would hold">
          <h3 className="px-4 py-2 text-xs font-medium">What the master would hold: compare this with the dealer software</h3>
          <DataTable label={`What ${read.account} would hold`} columns={HELD} rows={read.positions.slice(0, MOST_HELD)} rowKey={(p) => p.contract} minWidth={500} />
          {more > 0 && <p className="px-4 py-2 text-2xs text-muted-foreground">And {count(more, 'more contract')}, all on the page after saving</p>}
        </Panel>
      )}
    </>
  )
}

function UnreadLines({ read }: { read: TestRead }) {
  return (
    <Panel aria-label="Lines not read">
      <ul className="max-h-72 overflow-y-auto">
        {read.not_read.map((line, place) => (
          <li key={place} className="border-b px-4 py-2 last:border-b-0">
            {line.segment}
            {line.line !== null && `, line ${line.line.toLocaleString('en-IN')}`}: {line.reason}
            {line.text && <div className="font-mono text-2xs break-all text-muted-foreground">{line.text}</div>}
          </li>
        ))}
      </ul>
    </Panel>
  )
}

export function TestReadDialog({
  reads,
  busy = false,
  back = 'Back',
  onBack,
  refusal,
  action,
}: {
  reads: TestRead[]
  busy?: boolean
  back?: string
  onBack: () => void
  /** Why the action was refused. */
  refusal?: ReactNode
  /** The button that goes on with what was read. */
  action?: ReactNode
}) {
  const [showLines, setShowLines] = useState(false)
  const lines = reads.reduce((sum, read) => sum + unread(read), 0)
  const kinds = reads.map((read) => `${kindWords(read.kind)} files`).join(' and ')
  return (
    <AppDialog
      title={reads.length > 0 ? `Test read: ${kinds}` : 'Test read'}
      about={reads[0] ? readFrom(reads[0]) : 'All files are switched off, so nothing was read.'}
      width={700}
      busy={busy}
      onClose={onBack}
      buttons={
        <>
          <AppButton kind="quiet" disabled={busy} onClick={onBack}>
            {back}
          </AppButton>
          {lines > 0 && (
            <AppButton disabled={busy} onClick={() => setShowLines(!showLines)}>
              {showLines ? 'Hide the lines' : `Show the ${lines === 1 ? 'line' : `${lines.toLocaleString('en-IN')} lines`} not read`}
            </AppButton>
          )}
          {action}
        </>
      }
    >
      {refusal}
      {reads.map((read) => (
        <OneRead key={read.kind} read={read} />
      ))}
      {showLines && reads.filter((read) => read.not_read.length > 0).map((read) => <UnreadLines key={read.kind} read={read} />)}
      <p className="text-2xs text-muted-foreground">A test read changes nothing.</p>
    </AppDialog>
  )
}
