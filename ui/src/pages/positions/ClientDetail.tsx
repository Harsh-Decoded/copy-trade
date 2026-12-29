// One client: every position with its price and result of today, and below them what the client opened alone.
import { useState } from 'react'
import { StateBadge } from '@/components/app/badges'
import { AppButton } from '@/components/app/button'
import { Num, Rupees } from '@/components/app/numbers'
import { Nothing, TitledPanel } from '@/components/app/page'
import { DataTable, type Column } from '@/components/app/table'
import type { ClientPositions, PositionRow, PositionsView } from '@/lib/engine/corrections'
import { useCanSave } from '@/lib/engine/live'
import { price, signed } from '@/lib/format'
import { cn } from '@/lib/utils'
import type { OnAsk } from './ComparePanel'
import { ContractName, Picker } from './parts'
import { isDifference, isOnlyCounted, mayClose, mayCorrect, notShownWords, readWords, standingWords } from './words'

const Dim = ({ children }: { children: React.ReactNode }) => <span className="text-muted-foreground">{children}</span>

type OnForget = (client: ClientPositions, row: PositionRow) => void

export function ClientDetail({ view, may, onAsk, onForget }: { view: PositionsView; may: boolean; onAsk: OnAsk; onForget: OnForget }) {
  const canSave = useCanSave()
  // The first one with a difference is the one a person wants to see. It is chosen once: another client must not come
  // under the pointer while the page is open.
  const [picked, setPicked] = useState(() => (view.clients.find((c) => c.rows.some((r) => isDifference(r.standing))) ?? view.clients[0])?.id)
  const client = view.clients.find((c) => c.id === picked) ?? view.clients[0]
  if (!client) return null
  const isOld = client.not_read !== null
  const own = client.rows.filter((r) => r.is_own)
  const ours = client.rows.filter((r) => !r.is_own)
  const columns: Column<PositionRow>[] = [
    { id: 'contract', head: 'Contract', width: '25%', cell: (r) => <ContractName contract={r.contract} product={r.product} /> },
    {
      id: 'should',
      head: 'Should have',
      width: '9%',
      right: true,
      cell: (r) => (r.should === null ? <Dim>none</Dim> : <Num className={cn(r.should === 0 && 'text-muted-foreground')}>{signed(r.should)}</Num>),
    },
    {
      id: 'has',
      head: 'Has',
      width: '8%',
      right: true,
      cell: (r) => (r.has === null ? <Dim>not read</Dim> : <Num className={cn((isOld || r.has === 0) && 'text-muted-foreground')}>{signed(r.has)}</Num>),
    },
    { id: 'average', head: 'Average price (₹)', width: '12%', right: true, cell: (r) => r.average && <Num className={cn(isOld && 'text-muted-foreground')}>{price(r.average)}</Num> },
    { id: 'last', head: 'Last price (₹)', width: '11%', right: true, cell: (r) => (r.last_price ? <Num>{price(r.last_price)}</Num> : <Dim>none</Dim>) },
    { id: 'result', head: 'Result today', width: '10%', right: true, cell: (r) => <Rupees exact={r.result} /> },
    {
      id: 'state',
      head: 'State',
      cell: (r) => {
        const { tone, words } = standingWords(r.standing)
        return <StateBadge tone={tone}>{words}</StateBadge>
      },
    },
    {
      id: 'buttons',
      head: '',
      cell: (r) => (
        <div className="flex justify-end gap-1.5">
          {mayCorrect(r) && (
            <AppButton size="small" kind={isDifference(r.standing) ? 'primary' : 'outline'} disabled={!canSave} aria-label={`Correct ${r.contract} ${r.product} of ${client.name}`} onClick={() => onAsk('correct', client, r.key)}>
              Correct
            </AppButton>
          )}
          {(r.has !== 0 || isOld) && r.standing.is !== 'on_its_way' && (
            <AppButton size="small" disabled={!canSave || !mayClose(r)} aria-label={`Close ${r.contract} ${r.product} of ${client.name}`} onClick={() => onAsk('close', client, r.key)}>
              Close
            </AppButton>
          )}
          {isOnlyCounted(r) && (
            <AppButton size="small" disabled={!canSave} aria-label={`I closed ${r.contract} ${r.product} of ${client.name} myself`} onClick={() => onForget(client, r)}>
              I closed this myself
            </AppButton>
          )}
        </div>
      ),
    },
  ]
  const shown = may ? columns : columns.slice(0, -1)
  return (
    <TitledPanel
      title={`${client.name} in detail`}
      about={`${client.account}, ${client.size}. ${readWords(client, view.mode)}`}
      end={
        <div className="flex flex-wrap gap-1.5">
          {view.clients.length > 1 && <Picker label="Client in detail" value={client.id} onChange={setPicked} choices={view.clients} />}
          {may && (
            <AppButton size="small" disabled={!canSave || !ours.some(mayClose)} onClick={() => onAsk('close', client, null)}>
              Close all for {client.name}
            </AppButton>
          )}
        </div>
      }
    >
      {ours.length > 0 && <DataTable label={`Positions of ${client.name}`} columns={shown} rows={ours} rowKey={(r) => r.key} minWidth={1000} />}
      {ours.length === 0 && own.length === 0 && <Nothing>{client.name} holds nothing.</Nothing>}
      {own.length > 0 && (
        <>
          <div className="border-t px-4 pt-3 pb-2">
            <h3 className="font-medium">Opened by the client, not by the app</h3>
            <p className="text-2xs text-muted-foreground">Never corrected, never closed by “Close all” or by a limit. The result counts for the client’s limits.</p>
          </div>
          <DataTable label={`Positions ${client.name} opened alone`} columns={shown} rows={own} rowKey={(r) => r.key} minWidth={1000} />
        </>
      )}
      {client.not_shown > 0 && <p className="border-t px-4 py-2.5 text-2xs text-muted-foreground">{notShownWords(client)}</p>}
      <div className="flex items-center justify-between border-t px-4 py-2.5">
        <strong className="font-medium">{view.mode === 'live' ? 'Total of the account today' : 'Total today'}</strong>
        <Rupees exact={client.total} className="font-semibold" />
      </div>
    </TitledPanel>
  )
}
