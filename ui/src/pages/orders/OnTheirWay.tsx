// The orders that are not over yet, with Cancel for one or all.
import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { AppButton } from '@/components/app/button'
import { AskDialog } from '@/components/app/dialog'
import { Refusal } from '@/components/app/note'
import { Num, Units } from '@/components/app/numbers'
import { TitledPanel } from '@/components/app/page'
import { DataTable, type Column } from '@/components/app/table'
import { MarkBadge, SideTag, Two } from '@/components/run/parts'
import { useCanSave, useMe } from '@/lib/engine/live'
import { mirroring, onTheirWayQuery, runQuery, type OnItsWay } from '@/lib/engine/mirroring'
import { fmtTime } from '@/lib/format'
import { cancelWords, underOrder, waitWords, WHY } from './words'

const COLUMNS: Column<OnItsWay>[] = [
  { id: 'time', head: 'Time (IST)', width: '100px', cell: (o) => <Num>{fmtTime(o.written_at)}</Num> },
  { id: 'client', head: 'Client', cell: (o) => <Two first={<strong className="font-medium">{o.client}</strong>} second={WHY[o.why]} /> },
  {
    id: 'order',
    head: 'Order',
    cell: (o) => (
      <Two
        first={
          <>
            <SideTag side={o.is_buy ? 'buy' : 'sell'} /> <Units n={o.units} /> {o.contract}
          </>
        }
        second={`${o.opens ? 'Entry' : 'Exit'}, ${o.segment}, ${o.product}`}
      />
    ),
  },
  { id: 'limit', head: 'Limit', right: true, cell: (o) => <Num>{o.limit}</Num> },
  { id: 'state', head: 'State', cell: (o) => <Two first={<MarkBadge mark={o.state} />} second={underOrder(o)} /> },
]

function cancelColumn(isOff: boolean, onCancel: (order: OnItsWay) => void): Column<OnItsWay> {
  return {
    id: 'cancel',
    head: '',
    width: '90px',
    right: true,
    cell: (o) => (
      <AppButton size="small" disabled={isOff || o.is_cancelled} aria-label={`Cancel ${cancelWords(o)}`} onClick={() => onCancel(o)}>
        Cancel
      </AppButton>
    ),
  }
}

const AFTER = 'It is over when the order book of the broker says so. What was filled until then counts, and nothing is sent again for the rest.'

export function OnTheirWay() {
  const number = useQuery(runQuery).data?.on_their_way ?? 0
  const { data, error, refetch } = useQuery(onTheirWayQuery)
  const may = useMe().may.includes('daily_work')
  const canSave = useCanSave()
  const [asked, setAsked] = useState<OnItsWay | 'all' | null>(null)
  const orders = data ?? []
  const waiting = Math.max(0, number - orders.length)
  if (orders.length + waiting === 0 && !error && asked === null) return null
  const close = () => setAsked(null)
  return (
    <TitledPanel
      title="On their way"
      about={waitWords(orders.length, waiting)}
      end={
        may && (
          <AppButton kind="danger" size="small" disabled={!canSave || orders.length + waiting === 0} onClick={() => setAsked('all')}>
            Cancel all
          </AppButton>
        )
      }
    >
      {canSave && !data && <Refusal error={error} title="The orders on their way could not be read" onRetry={() => void refetch()} />}
      {orders.length > 0 && (
        <DataTable label="Orders on their way" columns={may ? [...COLUMNS, cancelColumn(!canSave, setAsked)] : COLUMNS} rows={orders} rowKey={(o) => o.id} minWidth={760} />
      )}
      {asked === 'all' && (
        <AskDialog title="Cancel every order on its way?" about="For all clients. Mirroring goes on with the next trades." action="Cancel all orders" keep="Keep them" onAction={mirroring.cancelAll} onClose={close}>
          <p>Entries are then missed and exits left open. Close those positions by hand on Positions.</p>
        </AskDialog>
      )}
      {asked !== null && asked !== 'all' && (
        <AskDialog title="Cancel this order?" about={cancelWords(asked)} action="Cancel the order" keep="Keep it" onAction={() => mirroring.cancel(asked.id)} onClose={close}>
          <p>{AFTER}</p>
        </AskDialog>
      )}
    </TitledPanel>
  )
}
