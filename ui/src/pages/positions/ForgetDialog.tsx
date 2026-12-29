// "I closed this myself": the app stops counting a position of a client, and sends nothing.
import { useState } from 'react'
import { AppButton } from '@/components/app/button'
import { AppDialog } from '@/components/app/dialog'
import { Banner, Refusal } from '@/components/app/note'
import { useSubmit } from '@/hooks/use-submit'
import { correctionCalls, type ClientPositions, type PositionRow } from '@/lib/engine/corrections'
import { useCanSave } from '@/lib/engine/live'
import { fmtClock, signed } from '@/lib/format'
import { Facts, Quiet } from './parts'

export function ForgetDialog({ client, row, isLive, onClose }: { client: ClientPositions; row: PositionRow; isLive: boolean; onClose: () => void }) {
  const canSave = useCanSave()
  // As the person sees it now: the engine refuses when it counts something else by then.
  const [{ counted, has }] = useState(row)
  const { busy, refusal, run } = useSubmit()
  const forget = async () => {
    if (await run(() => correctionCalls.forget(client.id, row.key, counted))) onClose()
  }
  return (
    <AppDialog
      title="Forget this position without an order?"
      about="Use this when you closed it in the trading software, or the broker did."
      width={520}
      busy={busy}
      onClose={onClose}
      onSubmit={() => canSave && void forget()}
      buttons={
        <>
          <AppButton kind="quiet" disabled={busy} onClick={onClose}>
            Cancel
          </AppButton>
          <AppButton type="submit" kind="primary" busy={busy} disabled={!canSave}>
            Forget it, send nothing
          </AppButton>
        </>
      }
    >
      <Facts
        facts={[
          ['Client', `${client.name} (${client.account}), ${client.size}`],
          [
            'Position',
            <span key="p">
              {signed(counted)} {row.contract} <Quiet>({row.product.toUpperCase()})</Quiet>
            </span>,
          ],
        ]}
      />
      {isLive && has !== null && has !== 0 && client.read_at && (
        <Banner tone="warning" title={`The broker still shows ${signed(has)} at ${fmtClock(client.read_at)}`}>
          If it is not closed there, it stays open and the app no longer looks after it. It is then listed as the client’s own position.
        </Banner>
      )}
      <p className="text-2xs text-muted-foreground">Nothing is sent. The app does not mirror this contract to the client again until the master has no position in it.</p>
      <Refusal error={refusal} title="The position was not forgotten" />
    </AppDialog>
  )
}
