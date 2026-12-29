// Changes the largest loss and the largest profit of a client for every day. A new limit counts at once, so the form
// says before Save when the result of today has already passed it.
import { useId, useState } from 'react'
import { AppButton } from '@/components/app/button'
import { AppDialog } from '@/components/app/dialog'
import { TextField } from '@/components/app/fields'
import { Banner, Refusal } from '@/components/app/note'
import { Switch } from '@/components/ui/switch'
import { useSubmit } from '@/hooks/use-submit'
import { useCanSave } from '@/lib/engine/live'
import { riskCalls, type ClientRisk } from '@/lib/engine/risk'
import { signedRupees } from '@/lib/format'
import { draftOf, passedNow } from './words'

const HINT = 'Whole rupees. Empty means no limit'

type Props = {
  client: ClientRisk
  /** It was opened with the switch in the table. */
  switchesOn?: boolean
  /** The setting for all clients: at a limit the app also closes what it opened. */
  closes: boolean
  onClose: () => void
}

export function LimitsDialog({ client, switchesOn = false, closes, onClose }: Props) {
  const watch = useId()
  const canSave = useCanSave()
  // The values the dialog opened with: a change by someone else meanwhile is refused by the engine, never written over.
  const [first] = useState(() => draftOf(client))
  const [draft, setDraft] = useState({ ...first, is_on: first.is_on || switchesOn })
  const { busy, refusal, fields, run } = useSubmit()
  const passed = passedNow(draft, client)
  const maySave = canSave && (client.version === 0 || JSON.stringify(draft) !== JSON.stringify(first))
  const save = async () => {
    if (await run(() => riskCalls.saveLimits(draft))) onClose()
  }
  return (
    <AppDialog
      title={`Limits of ${client.name} (${client.account})`}
      about={client.result === null ? 'A new limit counts at once. The result now is not known.' : `A new limit counts at once. The result now is ${signedRupees(client.result)}.`}
      width={520}
      busy={busy}
      onClose={onClose}
      onSubmit={() => maySave && void save()}
      buttons={
        <>
          <AppButton kind="quiet" disabled={busy} onClick={onClose}>
            Cancel
          </AppButton>
          <AppButton type="submit" kind="primary" busy={busy} disabled={!maySave}>
            Save
          </AppButton>
        </>
      }
    >
      <div className="grid grid-cols-2 items-start gap-3">
        <TextField label="Largest loss of the day (₹)" value={draft.loss} onChange={(loss) => setDraft({ ...draft, loss })} hint={HINT} error={fields.loss} inputMode="numeric" autoFocus />
        <TextField label="Largest profit of the day (₹)" value={draft.profit} onChange={(profit) => setDraft({ ...draft, profit })} hint={HINT} error={fields.profit} inputMode="numeric" />
      </div>
      {passed && (
        <Banner tone="warning" title="This limit is already passed">
          With {passed} the client gets no new trades from now on{closes && ', and everything the app opened for it is closed at once'}.
        </Banner>
      )}
      <div className="flex items-center gap-2.5">
        <Switch id={watch} checked={draft.is_on} onCheckedChange={(is_on) => setDraft({ ...draft, is_on })} />
        <label htmlFor={watch}>Watch these limits</label>
      </div>
      <Refusal error={refusal} title="The limits were not saved" />
    </AppDialog>
  )
}
