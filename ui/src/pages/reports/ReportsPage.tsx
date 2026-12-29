// Reports: one report for each day and mode, made by the app itself at the end of the day.
import { useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import { ExternalLinkIcon, LayersIcon } from 'lucide-react'
import { Chip, StateBadge } from '@/components/app/badges'
import { AppButton } from '@/components/app/button'
import { Banner, Note, Refusal } from '@/components/app/note'
import { Money, Num, Rupees, Signed } from '@/components/app/numbers'
import { Loading, Nothing, PageHead, Panel, TitledPanel } from '@/components/app/page'
import { ChoicePicker, DayPicker, dayOf, type PickedDay } from '@/components/app/pickers'
import { DataTable, type Column } from '@/components/app/table'
import { Two } from '@/components/run/parts'
import { MODE } from '@/components/run/words'
import { useNow } from '@/hooks/use-now'
import { useSubmit } from '@/hooks/use-submit'
import { useToday } from '@/hooks/use-today'
import { useCanSave, useMe } from '@/lib/engine/live'
import { reports, reportsQuery, type ClientDay, type DayProblem, type Missed, type OpenPosition, type Report, type Reports } from '@/lib/engine/reports'
import type { Mode } from '@/lib/engine/types'
import { fmtShortDay, fmtTime, price } from '@/lib/format'
import { toastDone, toastFailure } from '@/lib/toast'
import { chips, closedByBroker, dealtWith, difference, madeWords, missedTrade, noReport, problemsChip, reportNote } from './words'

const RESULT: Column<ClientDay>[] = [
  { id: 'client', head: 'Client', cell: (c) => <Two first={<strong className="font-medium">{c.name}</strong>} second={[c.account, ...c.masters].filter(Boolean).join(' · ')} /> },
  {
    id: 'orders',
    head: 'Orders',
    right: true,
    cell: (c) => (
      <Two
        first={<Num>{c.orders.toLocaleString('en-IN')}</Num>}
        second={c.orders > c.filled && <span className="text-warning">{(c.orders - c.filled).toLocaleString('en-IN')} not filled</span>}
      />
    ),
  },
  { id: 'booked', head: 'Booked', right: true, cell: (c) => <Money exact={c.money.booked} /> },
  { id: 'open', head: 'Open', right: true, cell: (c) => <Two first={<Money exact={c.money.open} />} second={!c.is_complete && 'a price is missing'} /> },
  { id: 'total', head: 'Total', right: true, cell: (c) => <Money exact={c.money.total} /> },
]

const OPEN: Column<OpenPosition>[] = [
  { id: 'client', head: 'Client', cell: (p) => p.client },
  { id: 'contract', head: 'Contract', cell: (p) => <Two first={p.contract} second={`${p.product} · ${p.master}`} /> },
  { id: 'has', head: 'Has', right: true, cell: (p) => <Signed n={p.has} /> },
  {
    id: 'should',
    head: 'Should have',
    right: true,
    cell: (p) => {
      const words = difference(p.has, p.should_have)
      return <Two first={<Signed n={p.should_have} />} second={words && <span title={p.why ?? undefined}><StateBadge tone="bad">{words}</StateBadge></span>} />
    },
  },
  { id: 'price', head: 'Price', right: true, cell: (p) => (p.price === null ? <span className="text-muted-foreground">no price</span> : <Num>{price(p.price)}</Num>) },
  { id: 'open', head: 'Open', right: true, cell: (p) => (p.open === null ? <span className="text-muted-foreground">not known</span> : <Money exact={p.open} />) },
]

const PROBLEMS: Column<DayProblem>[] = [
  { id: 'time', head: 'Time (IST)', width: '100px', cell: (p) => <Num>{fmtTime(p.at)}</Num> },
  { id: 'what', head: 'What', cell: (p) => <Two first={p.title} second={p.details} /> },
  { id: 'done', head: 'Dealt with', cell: (p) => <StateBadge tone={p.done_at ? 'ok' : p.is_red ? 'bad' : 'warning'}>{dealtWith(p)}</StateBadge> },
]

const MISSED: Column<Missed>[] = [
  { id: 'time', head: 'Time (IST)', width: '100px', cell: (m) => <Num>{fmtTime(m.at)}</Num> },
  { id: 'trade', head: 'Trade', cell: (m) => <Two first={missedTrade(m)} second={`${m.contract} · ${m.master}`} /> },
  {
    id: 'why',
    head: 'Why',
    cell: (m) => (
      <ul className="grid gap-1">
        {m.reasons.map((r) => (
          <li key={`${r.is_left_open} ${r.words}`}>
            <Two first={r.words} second={`${r.is_left_open ? 'Exit left open' : 'Entry missed'}: ${r.clients.join(', ')}`} />
          </li>
        ))}
      </ul>
    ),
  },
]

function Content({ report: { content } }: { report: Report }) {
  const { clients, total, counts } = content
  // The sum is one more line of the table, so that its numbers stand under the others.
  const all: ClientDay = { name: 'All clients', account: '', masters: [], orders: counts.orders, filled: counts.filled, money: total, is_complete: clients.every((c) => c.is_complete) }
  const results = [...clients, all]
  const problems = problemsChip(content)
  const leftOut = closedByBroker(content.closed_by_broker)
  return (
    <>
      <div className="flex flex-wrap gap-2">
        <span className="inline-flex min-h-7 items-center gap-2 rounded-md border bg-card px-2.5">
          Result <Rupees exact={total.total} />
        </span>
        {chips(content).map(({ name, tone, words }) => (
          <Chip key={name} name={name} tone={tone}>
            {words}
          </Chip>
        ))}
        <Chip name="Problems" tone={problems.tone}>
          {problems.words}
        </Chip>
      </div>
      <div className="flex flex-wrap items-start gap-4">
        <div className="grid min-w-0 flex-[8_1_560px] gap-4">
          <TitledPanel title="Result of each client" about="In rupees, before brokerage and taxes">
            {clients.length > 0 ? <DataTable label="Result of each client" columns={RESULT} rows={results} rowKey={(c) => results.indexOf(c)} minWidth={540} /> : <Nothing>There was no client on this day.</Nothing>}
          </TitledPanel>
          <TitledPanel title="Still open" about="Units: + bought, − sold">
            {content.open.length > 0 ? (
              <DataTable label="Still open" columns={OPEN} rows={content.open} rowKey={(p) => content.open.indexOf(p)} minWidth={600} />
            ) : (
              <Nothing>{leftOut ? 'Nothing else was open.' : 'No client held anything at the end.'}</Nothing>
            )}
            {leftOut && <p className="border-t px-4 py-2.5 text-2xs text-muted-foreground">{leftOut}</p>}
          </TitledPanel>
        </div>
        <div className="grid min-w-0 flex-[5_1_380px] gap-4">
          <TitledPanel title="Problems" about="Everything that was raised on this day">
            {content.problems.length > 0 ? <DataTable label="Problems" columns={PROBLEMS} rows={content.problems} rowKey={(p) => content.problems.indexOf(p)} minWidth={380} /> : <Nothing>There was no problem.</Nothing>}
          </TitledPanel>
          <TitledPanel title="Master trades not mirrored" about="Entries that a client missed, and exits left open">
            {content.not_mirrored.length > 0 ? (
              <DataTable label="Master trades not mirrored" columns={MISSED} rows={content.not_mirrored} rowKey={(m) => content.not_mirrored.indexOf(m)} minWidth={380} />
            ) : (
              <Nothing>No client missed a trade that it should have got.</Nothing>
            )}
          </TitledPanel>
        </div>
      </div>
    </>
  )
}

export function ReportsPage() {
  const queries = useQueryClient()
  const today = useToday()
  const now = useNow(30_000)
  const canSave = useCanSave()
  const mayMake = useMe().may.includes('daily_work')
  // Until a day is picked the engine chooses: today, or the last report on a day without trading.
  const [picked, setPicked] = useState<PickedDay | undefined>()
  const [mode, setMode] = useState<Mode | null>(null)
  const { data: view, error, isPending, refetch } = useQuery(reportsQuery({ day: picked === undefined ? null : dayOf(picked, today), mode }))
  const making = useSubmit()
  const opening = useSubmit()
  const report = view?.report
  const make = () =>
    void making.run(async () => {
      try {
        await reports.make()
        setPicked('today')
        // It is of the mode that runs now.
        setMode(null)
        toastDone('The report was made')
      } catch (e) {
        toastFailure('No report was made', e)
      }
      await queries.invalidateQueries({ queryKey: ['daily'] })
    })
  const open = ({ day, mode }: Reports) => void opening.run(() => reports.open(day, mode).catch((e: unknown) => toastFailure('The report was not opened', e)))
  const note = view && report && reportNote(view, report)
  const last = view?.days.find((day) => day !== view.day)
  const nothing = view && !report ? noReport(view, now) : null
  return (
    <>
      <PageHead title="Reports" about={view && report ? madeWords(view, report) : 'What every client made, day by day.'}>
        {view && report && (
          <>
            {mayMake && view.day === today && (
              <AppButton busy={making.busy} disabled={!canSave} onClick={make}>
                Make again
              </AppButton>
            )}
            <AppButton kind="primary" busy={opening.busy} disabled={!canSave} onClick={() => open(view)}>
              {!opening.busy && <ExternalLinkIcon />}
              Open in Excel
            </AppButton>
          </>
        )}
      </PageHead>
      {canSave && !view && <Refusal error={error} title="The reports could not be read" onRetry={() => void refetch()} />}
      <div className="flex flex-wrap gap-2">
        <DayPicker value={picked ?? (view && view.day !== today ? view.day : 'today')} onChange={setPicked} today={today} first={view?.days.at(-1)} everyDay={false} />
        {view && view.modes.length > 1 && (
          <ChoicePicker label="Mode" icon={<LayersIcon />} value={view.mode} onChange={(value) => setMode(value as Mode)} choices={view.modes.map((value) => ({ value, words: MODE[value] }))} />
        )}
      </div>
      {isPending && (
        <Panel>
          <Loading rows={8} />
        </Panel>
      )}
      {note && (
        <Note tone="info" title={note.title}>
          {note.text}
        </Note>
      )}
      {report?.file_problem && (
        <Banner
          tone="warning"
          title={report.file ? 'The Excel file is in the folder in the app’s data, not in yours' : 'The Excel file could not be written'}
          end={
            <AppButton size="small" nativeButton={false} render={<Link to="/settings" search={{ section: 'end-of-day' }} />}>
              See the folder
            </AppButton>
          }
        >
          {report.file_problem}
        </Banner>
      )}
      {report && <Content report={report} />}
      {view && nothing && (
        <Panel className="flex flex-col items-center gap-2.5 px-5 py-14 text-center">
          <h2 className="text-base font-semibold">{nothing.title}</h2>
          <p className="max-w-[480px] text-muted-foreground">{nothing.text}</p>
          <div className="mt-1 flex flex-wrap justify-center gap-2">
            {mayMake && view.day === today && (
              <AppButton kind="primary" busy={making.busy} disabled={!canSave} onClick={make}>
                Make it now
              </AppButton>
            )}
            {last && <AppButton onClick={() => setPicked(last === today ? 'today' : last)}>Report of {fmtShortDay(last, today)}</AppButton>}
          </div>
        </Panel>
      )}
    </>
  )
}
