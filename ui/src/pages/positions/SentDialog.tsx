// What became of several orders, kept current while it is open. What did not go stands first, with what to do.
import { useState } from 'react'
import { useQueries } from '@tanstack/react-query'
import { StateBadge } from '@/components/app/badges'
import { AppButton } from '@/components/app/button'
import { AppDialog } from '@/components/app/dialog'
import { Panel } from '@/components/app/page'
import { DataTable, type Column } from '@/components/app/table'
import { positionsQuery, type Ask, type Line, type Sent } from '@/lib/engine/corrections'
import { count } from '@/lib/format'
import { byClient, lineKey, outcomeOf, type Outcome } from './words'

type Row = { id: string; client: string; contract: string; outcome: Outcome }

/** Lines that are not done one by one; those that are, together for each client. */
function rowsOf(all: { line: Line; outcome: Outcome }[]): Row[] {
  const open = all.filter(({ outcome }) => !outcome.isDone)
  const done = all.filter(({ outcome }) => outcome.isDone)
  return [
    ...open.map(({ line, outcome }) => ({ id: lineKey(line), client: line.client, contract: line.contract, outcome })),
    ...byClient(done, ({ line }) => line.client_id).map((of) => {
      const { line, outcome } = of[0]!
      return { id: `${line.client_id}`, client: line.client, contract: of.length === 1 ? line.contract : count(of.length, 'position'), outcome }
    }),
  ]
}

export function SentDialog({ ask, lines, answers, onAgain, onClose }: { ask: Ask; lines: Line[]; answers: Sent[]; onAgain: () => void; onClose: () => void }) {
  const masters = [...new Set(lines.map((l) => l.master_id))]
  const views = useQueries({ queries: masters.map((id) => positionsQuery(id)) })
  const [sentAt] = useState(() => Date.now())
  // Positions from before the orders say nothing about them.
  const clients = views.flatMap(({ data, dataUpdatedAt }) => (data && dataUpdatedAt > sentAt ? data.clients : []))
  const answerOf = new Map(answers.map((a) => [lineKey(a), a]))
  // A line without its tick was left out by the person: it is not part of the result.
  const all = lines.flatMap((line) => (answerOf.has(lineKey(line)) || line.refused ? [{ line, outcome: outcomeOf(ask.what, line, answerOf.get(lineKey(line)), clients) }] : []))
  const done = all.filter(({ outcome }) => outcome.isDone).length
  const failed = all.filter(({ outcome }) => outcome.tone === 'bad').length
  const columns: Column<Row>[] = [
    { id: 'client', head: 'Client', cell: (r) => r.client },
    { id: 'contract', head: 'Contract', cell: (r) => r.contract },
    { id: 'state', head: 'State', cell: (r) => <StateBadge tone={r.outcome.tone}>{r.outcome.words}</StateBadge> },
    { id: 'todo', head: 'What to do', width: '40%', cell: (r) => r.outcome.todo ?? '' },
  ]
  return (
    <AppDialog
      title={`${done} of ${count(all.length, 'position is', 'positions are')} ${ask.what === 'close' ? 'closed' : 'corrected'}`}
      about="You can leave this window: the list of problems keeps what is left."
      width={780}
      onClose={onClose}
      buttons={
        <>
          {failed > 0 && <AppButton onClick={onAgain}>{`Try the ${failed} again`}</AppButton>}
          <AppButton kind="primary" autoFocus onClick={onClose}>
            Done
          </AppButton>
        </>
      }
    >
      <Panel aria-label="Result of the orders" className="[&_tr:first-child]:border-t-0">
        <DataTable label="Result of the orders" columns={failed > 0 ? columns : columns.slice(0, -1)} rows={rowsOf(all)} rowKey={(r) => r.id} minWidth={600} />
      </Panel>
    </AppDialog>
  )
}
