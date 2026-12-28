// The Instruments page: today's contracts with their lot sizes, to look one up and to see what the list does not have.
import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { Tick } from '@/components/app/fields'
import { Banner, Refusal } from '@/components/app/note'
import { Num, Signed, Units } from '@/components/app/numbers'
import { Loading, Nothing, PageHead, Panel } from '@/components/app/page'
import { DataTable, SearchBox, type Column } from '@/components/app/table'
import { useDebounced } from '@/hooks/use-debounced'
import { useCanSave } from '@/lib/engine/live'
import { instrumentsQuery } from '@/lib/engine/queries'
import type { InstrumentRow, Segment } from '@/lib/engine/types'
import { SEGMENTS } from '@/lib/engine/words'
import { fmtDay, price } from '@/lib/format'
import { aboutWords, foundWords, notListedWords } from './words'

const TYPING_MS = 200

const COLUMNS: Column<InstrumentRow>[] = [
  { id: 'contract', head: 'Contract', cell: (i) => <strong className="font-medium">{i.contract}</strong> },
  { id: 'segment', head: 'Segment', cell: (i) => i.segment },
  { id: 'expiry', head: 'Expiry', cell: (i) => i.expiry && <Num>{fmtDay(i.expiry)}</Num> },
  { id: 'lot', head: 'Lot', right: true, cell: (i) => <Units n={i.lot} /> },
  { id: 'step', head: 'Price step (₹)', right: true, cell: (i) => <Num>{price(i.price_step)}</Num> },
  { id: 'freeze', head: 'Freeze quantity', right: true, cell: (i) => i.freeze !== null && <Units n={i.freeze} /> },
  { id: 'number', head: 'Contract number', right: true, cell: (i) => <Num>{i.number}</Num> },
  { id: 'held', head: 'Master holds', right: true, cell: (i) => i.held !== 0 && <Signed n={i.held} /> },
]

export function InstrumentsPage() {
  const canSave = useCanSave()
  const [text, setText] = useState('')
  const [segments, setSegments] = useState<Segment[]>([])
  const [onlyHeld, setOnlyHeld] = useState(false)
  const query = { text: useDebounced(text, TYPING_MS), segments, only_held: onlyHeld }
  const { data: view, error, isPending, refetch } = useQuery(instrumentsQuery(query))
  const missing = notListedWords(view?.not_listed ?? [])
  const flip = (segment: Segment, on: boolean) => setSegments(on ? [...segments, segment] : segments.filter((s) => s !== segment))
  return (
    <>
      <PageHead title="Instruments" about={aboutWords(view)} />
      {canSave && !view && <Refusal error={error} title="The contracts could not be read" onRetry={() => void refetch()} />}
      {isPending && <Loading />}
      {missing && (
        <Banner tone="warning" title={missing.title}>
          {missing.text}
        </Banner>
      )}
      {view?.loaded_at && (
        <Panel aria-label="Contracts">
          <div className="flex flex-wrap items-center gap-x-3.5 gap-y-2 px-4 py-2.5">
            <SearchBox label="Find a contract" value={text} onChange={setText} className="w-80" />
            {SEGMENTS.map(({ value, words }) => (
              <Tick key={value} words={words} checked={segments.includes(value)} onChange={(on) => flip(value, on)} />
            ))}
            <Tick words="Only what the master holds" checked={onlyHeld} onChange={setOnlyHeld} />
            <span role="status" className="ml-auto text-muted-foreground">
              {foundWords(view)}
            </span>
          </div>
          {view.rows.length > 0 ? (
            <DataTable label="Contracts" columns={COLUMNS} rows={view.rows} rowKey={(i) => `${i.segment} ${i.number}`} minWidth={960} />
          ) : (
            <Nothing>No contract fits.</Nothing>
          )}
        </Panel>
      )}
    </>
  )
}
