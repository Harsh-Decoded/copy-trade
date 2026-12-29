// Takes the broker's count of the master over, where the trade files do not explain it. No order is sent.
import { useState } from 'react'
import { AppButton } from '@/components/app/button'
import { AppDialog } from '@/components/app/dialog'
import { Refusal } from '@/components/app/note'
import { Num } from '@/components/app/numbers'
import { Panel } from '@/components/app/page'
import { DataTable, type Column } from '@/components/app/table'
import { useSubmit } from '@/hooks/use-submit'
import { correctionCalls, type MasterDifference } from '@/lib/engine/corrections'
import { useCanSave } from '@/lib/engine/live'
import { signed } from '@/lib/format'
import { ContractName } from './parts'
import { mayBe } from './words'

const COLUMNS: Column<MasterDifference>[] = [
  { id: 'contract', head: 'Contract', cell: (r) => <ContractName contract={r.contract} product={r.product} /> },
  { id: 'counted', head: 'This app counts', right: true, cell: (r) => <Num>{signed(r.counted)}</Num> },
  { id: 'at_broker', head: 'The broker counts', right: true, cell: (r) => <Num>{signed(r.at_broker)}</Num> },
  { id: 'may_be', head: 'What it can be', cell: (r) => <span className="text-muted-foreground">{mayBe(r)}</span> },
]

export function TakeOverDialog({ masterId, rows, onClose }: { masterId: number; rows: MasterDifference[]; onClose: () => void }) {
  const canSave = useCanSave()
  // What the person reads is what they confirm, also when the list changes behind the dialog.
  const [seen] = useState(rows)
  const { busy, refusal, run } = useSubmit()
  const takeOver = async () => {
    if (await run(() => correctionCalls.takeOver(masterId, seen))) onClose()
  }
  return (
    <AppDialog
      title="Take over the master’s positions from the broker?"
      about="Nothing is sent. The app only changes what it counts for the master."
      width={780}
      busy={busy}
      onClose={onClose}
      onSubmit={() => canSave && void takeOver()}
      buttons={
        <>
          <AppButton kind="quiet" disabled={busy} onClick={onClose}>
            Cancel
          </AppButton>
          <AppButton type="submit" kind="primary" busy={busy} disabled={!canSave}>
            {seen.length === 1 ? 'Take it over' : seen.length === 2 ? 'Take over both' : `Take over all ${seen.length}`}
          </AppButton>
        </>
      }
    >
      <Panel aria-label="What differs" className="[&_tr:first-child]:border-t-0">
        <DataTable label="What differs" columns={COLUMNS} rows={seen} rowKey={(r) => r.key} minWidth={640} />
      </Panel>
      <p className="text-2xs text-muted-foreground">
        Afterwards the clients show what is missing or too many, and you correct them when you want. Delivery shares (CNC) are not compared,
        because the broker takes them off its list after a day.
      </p>
      <Refusal error={refusal} title="Nothing was taken over" />
    </AppDialog>
  )
}
