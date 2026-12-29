// Lets a client that reached a limit open positions again today, with another limit for today or none.
import { useState } from 'react'
import { AppButton } from '@/components/app/button'
import { AppDialog } from '@/components/app/dialog'
import { ChoiceCards, TextField } from '@/components/app/fields'
import { Refusal } from '@/components/app/note'
import { useSubmit } from '@/hooks/use-submit'
import { useCanSave } from '@/lib/engine/live'
import { riskCalls, type ClientRisk, type RiskState } from '@/lib/engine/risk'
import { fmtClock, signedRupees } from '@/lib/format'
import { limitWords } from './words'

export type Stopped = Extract<RiskState, { is: 'only_closing' }>

export function AllowAgainDialog({ client, stop, onClose }: { client: ClientRisk; stop: Stopped; onClose: () => void }) {
  const canSave = useCanSave()
  const [how, setHow] = useState<'larger' | 'none'>('larger')
  const [limit, setLimit] = useState('')
  const { busy, refusal, fields, run } = useSubmit()
  const { side } = stop
  const normal = side === 'loss' ? client.loss : client.profit
  const maySave = canSave && (how === 'none' || limit.trim() !== '')
  const allow = async () => {
    if (await run(() => riskCalls.allowAgain(client.id, how === 'none' ? null : limit))) onClose()
  }
  return (
    <AppDialog
      title={`Let ${client.name} trade again today?`}
      about={`Stopped at ${fmtClock(stop.at)} with ${signedRupees(stop.result)}. The result now is ${client.result === null ? 'not known' : signedRupees(client.result)}.`}
      width={520}
      busy={busy}
      onClose={onClose}
      onSubmit={() => maySave && void allow()}
      buttons={
        <>
          <AppButton kind="quiet" disabled={busy} onClick={onClose}>
            Cancel
          </AppButton>
          <AppButton type="submit" kind="primary" busy={busy} disabled={!maySave}>
            Allow again
          </AppButton>
        </>
      }
    >
      <ChoiceCards
        legend="For the rest of today"
        value={how}
        onChange={setHow}
        choices={[
          { value: 'larger', words: `Stop again at a larger ${side}`, about: 'The app keeps watching for the rest of today.' },
          { value: 'none', words: `No ${side} limit for the rest of today`, about: `No ${side} stops this client today.` },
        ]}
      />
      {how === 'larger' && (
        <div className="w-[240px]">
          <TextField
            label={side === 'loss' ? 'Loss limit for today (₹)' : 'Profit limit for today (₹)'}
            value={limit}
            onChange={setLimit}
            hint={`More than the ${side} of ${signedRupees(stop.result).slice(1)}`}
            error={fields.limit}
            inputMode="numeric"
            autoFocus
          />
        </div>
      )}
      <p className="text-2xs text-muted-foreground">
        {normal !== null && `Tomorrow the normal limit of ${limitWords(side, normal)} counts again. `}
        Trades missed meanwhile are not sent.
      </p>
      <Refusal error={refusal} title="The client was not allowed again" />
    </AppDialog>
  )
}
