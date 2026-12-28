// What went wrong, in plain words with what to do. Nothing disappears: a person marks it as done, or it is solved by itself.
import { useState } from 'react'
import { useInfiniteQuery } from '@tanstack/react-query'
import { markTone, StateBadge } from '@/components/app/badges'
import { AppButton } from '@/components/app/button'
import { Tick } from '@/components/app/fields'
import { Refusal } from '@/components/app/note'
import { Num } from '@/components/app/numbers'
import { Loading, Nothing } from '@/components/app/page'
import { DataTable, type Column } from '@/components/app/table'
import { PathPanel } from '@/components/run/PathPanel'
import { useSubmit } from '@/hooks/use-submit'
import { useToday } from '@/hooks/use-today'
import { useCanSave, useMe } from '@/lib/engine/live'
import { mirroring, problemsQuery, type ProblemRow } from '@/lib/engine/mirroring'
import { fmtDayTime, fmtTime, istDay } from '@/lib/format'
import { toastFailure } from '@/lib/toast'
import { doneWords, openWords } from './words'

function DoneButton({ problem }: { problem: ProblemRow }) {
  const canSave = useCanSave()
  const { busy, run } = useSubmit()
  const done = () => void run(() => mirroring.markDone(problem.id).catch((e: unknown) => toastFailure('The problem was not marked as done', e)))
  return (
    <AppButton size="small" busy={busy} disabled={!canSave} aria-label={`Mark as done: ${problem.title}`} onClick={done}>
      Mark as done
    </AppButton>
  )
}

export function ProblemsTab() {
  const today = useToday()
  const canRead = useCanSave()
  const may = useMe().may.includes('daily_work')
  const [onlyOpen, setOnlyOpen] = useState(false)
  const [step, setStep] = useState<number | null>(null)
  const { data, error, isPending, refetch, fetchNextPage, hasNextPage, isFetchingNextPage } = useInfiniteQuery(problemsQuery(onlyOpen))
  const rows = data?.pages.flatMap((p) => p.rows) ?? []
  const columns: Column<ProblemRow>[] = [
    { id: 'time', head: 'Time (IST)', width: '12%', cell: (p) => <Num>{istDay(p.at) === today ? fmtTime(p.at) : fmtDayTime(p.at)}</Num> },
    { id: 'kind', head: 'Kind', width: '12%', cell: (p) => <StateBadge tone={p.done_at ? 'neutral' : markTone(p.mark)}>{p.mark.words}</StateBadge> },
    {
      id: 'what',
      head: 'What happened',
      cell: (p) => (
        <>
          {p.title}
          {p.details && <div className="text-2xs text-muted-foreground">{p.details}</div>}
          {p.step_id !== null && (
            <button type="button" className="rounded-sm text-2xs text-primary hover:underline" onClick={() => setStep(p.step_id)}>
              See the trade
            </button>
          )}
        </>
      ),
    },
    { id: 'to_do', head: 'What to do', width: '27%', cell: (p) => p.to_do },
    {
      id: 'done',
      head: 'Done',
      width: '15%',
      cell: (p) => {
        if (p.done_at) return <span className="text-muted-foreground">{doneWords(p, today)}</span>
        return may ? <DoneButton problem={p} /> : 'Open'
      },
    },
  ]
  return (
    <>
      <div className="flex flex-wrap items-center justify-between gap-2 px-4 py-3">
        <span role="status" className="text-muted-foreground">
          {data && openWords(data.pages[0]?.open ?? 0)}
        </span>
        <Tick words="Only open ones" checked={onlyOpen} onChange={setOnlyOpen} />
      </div>
      {error && canRead && (
        <div className="px-4 pb-4">
          <Refusal error={error} title="The problems could not be read" onRetry={() => void refetch()} />
        </div>
      )}
      {isPending && <Loading />}
      {data && (rows.length > 0 ? <DataTable label="Problems" columns={columns} rows={rows} rowKey={(p) => p.id} minWidth={900} /> : <Nothing>{onlyOpen ? 'No problem is open.' : 'There was no problem yet.'}</Nothing>)}
      {hasNextPage && (
        <div className="flex justify-center border-t p-2">
          <AppButton size="small" busy={isFetchingNextPage} onClick={() => void fetchNextPage()}>
            Show earlier ones
          </AppButton>
        </div>
      )}
      {step !== null && <PathPanel id={step} onClose={() => setStep(null)} />}
    </>
  )
}
