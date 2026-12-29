// Every contract of the master, with what each client has of it. A red number is different from what it should be.
import { useState } from 'react'
import { StateBadge } from '@/components/app/badges'
import { AppButton } from '@/components/app/button'
import { Num } from '@/components/app/numbers'
import { Nothing, TitledPanel } from '@/components/app/page'
import { DataTable, type Column } from '@/components/app/table'
import { Switch } from '@/components/ui/switch'
import type { Ask, ClientPositions, PositionRow, PositionsView } from '@/lib/engine/corrections'
import { useCanSave } from '@/lib/engine/live'
import { signed } from '@/lib/format'
import { cn } from '@/lib/utils'
import { ContractName } from './parts'
import { compared, hasDifference, isDifference, mayClose, rowWords, type Compared } from './words'

export type OnAsk = (what: Ask['what'], client: ClientPositions | null, key: string | null) => void

const Dim = ({ children }: { children: React.ReactNode }) => <span className="whitespace-nowrap text-muted-foreground">{children}</span>

function Cell({ row, isRead }: { row: PositionRow | undefined; isRead: boolean }) {
  if (!row) return isRead ? <Dim>not mirrored</Dim> : <Dim>not read</Dim>
  const { standing, has, should } = row
  if (standing.is === 'not_read' || has === null) return <Dim>not read</Dim>
  if (isDifference(standing)) {
    return (
      <Num className="rounded-sm bg-destructive/14 px-1.5 py-0.5 text-destructive">
        {standing.is === 'count_differs' ? signed(has) : `${signed(has)} of ${signed(should ?? 0)}`}
      </Num>
    )
  }
  if (should === null && has === 0) return <Dim>not mirrored</Dim>
  return (
    <span>
      <Num className={cn(has === 0 && 'text-muted-foreground')}>{signed(has)}</Num>
      {standing.is === 'waits' && <div className="text-2xs leading-4 text-muted-foreground">waits</div>}
      {standing.is === 'on_its_way' && <div className="text-2xs leading-4 text-warning">to {signed(should ?? 0)}</div>}
    </span>
  )
}

export function ComparePanel({ view, may, onAsk }: { view: PositionsView; may: boolean; onAsk: OnAsk }) {
  const canSave = useCanSave()
  const [onlyDifferent, setOnlyDifferent] = useState(false)
  const all = compared(view)
  const rows = onlyDifferent ? all.filter(hasDifference) : all
  const isDifferent = all.some(hasDifference)
  const { clients } = view
  const columns: Column<Compared>[] = [
    { id: 'contract', head: 'Contract', cell: (r) => <ContractName contract={r.contract} product={r.product} /> },
    { id: 'master', head: 'Master', right: true, cell: (r) => <Num className={cn(r.units === 0 && 'text-muted-foreground')}>{signed(r.units)}</Num> },
    ...clients.map((client, i): Column<Compared> => ({
      id: `client-${client.id}`,
      head: client.name,
      under: client.size,
      right: true,
      cell: (r) => <Cell row={r.cells[i]} isRead={!client.not_read} />,
    })),
    {
      id: 'state',
      head: 'State',
      cell: (r) => {
        const { tone, words } = rowWords(r, clients)
        return <StateBadge tone={tone}>{words}</StateBadge>
      },
    },
    {
      id: 'buttons',
      head: '',
      right: true,
      cell: (r) =>
        hasDifference(r) ? (
          <AppButton size="small" kind="primary" disabled={!canSave} aria-label={`Correct ${r.contract} ${r.product}`} onClick={() => onAsk('correct', null, r.key)}>
            Correct
          </AppButton>
        ) : (
          <AppButton
            size="small"
            disabled={!canSave || !r.cells.some((c) => c && mayClose(c))}
            aria-label={`Close ${r.contract} ${r.product} for every client`}
            onClick={() => onAsk('close', null, r.key)}
          >
            Close
          </AppButton>
        ),
    },
  ]
  return (
    <TitledPanel
      title="Compared with the master"
      about="What each client should have is the master’s position times the size. A red number is different."
      end={
        <div className="flex flex-wrap items-center gap-2">
          <span className="flex items-center gap-2">
            <Switch id="only-differences" checked={onlyDifferent} onCheckedChange={setOnlyDifferent} />
            <label htmlFor="only-differences">Only differences</label>
          </span>
          {may && (
            <AppButton size="small" disabled={!canSave || !isDifferent} onClick={() => onAsk('correct', null, null)}>
              Correct all differences
            </AppButton>
          )}
        </div>
      }
    >
      {rows.length > 0 ? (
        <DataTable label="Compared with the master" columns={may ? columns : columns.slice(0, -1)} rows={rows} rowKey={(r) => r.key} minWidth={560 + clients.length * 110} />
      ) : (
        <Nothing>{onlyDifferent ? 'No difference between the master and its clients.' : 'Nobody holds a position that the app mirrors.'}</Nothing>
      )}
    </TitledPanel>
  )
}
