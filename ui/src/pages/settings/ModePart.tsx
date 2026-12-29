// Settings, Mirroring: TEST or LIVE for the whole app. LIVE is typed, because real orders can go out from then on.
import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { ModeBadge } from '@/components/app/badges'
import { AppButton } from '@/components/app/button'
import { AppDialog, AskDialog } from '@/components/app/dialog'
import { TextField } from '@/components/app/fields'
import { Refusal } from '@/components/app/note'
import { useSubmit } from '@/hooks/use-submit'
import { useCanSave, useMe } from '@/lib/engine/live'
import { mirroring, runQuery } from '@/lib/engine/mirroring'
import { Hint, SettingsPart } from './parts'

const TYPED = 'LIVE'

function ToLiveDialog({ onClose }: { onClose: () => void }) {
  const [typed, setTyped] = useState('')
  const { busy, refusal, fields, run } = useSubmit()
  const isReady = useCanSave() && typed.trim() === TYPED
  const act = async () => {
    if (await run(() => mirroring.switchMode('live', typed))) onClose()
  }
  return (
    <AppDialog
      title="Switch the app to LIVE?"
      about="For all masters and all clients. Nothing is sent before someone presses Start."
      width={520}
      busy={busy}
      onClose={onClose}
      onSubmit={() => isReady && void act()}
      buttons={
        <>
          <AppButton disabled={busy} onClick={onClose}>
            Cancel
          </AppButton>
          <AppButton type="submit" kind="danger" busy={busy} disabled={!isReady}>
            Switch to LIVE now
          </AppButton>
        </>
      }
    >
      <ul className="flex list-disc flex-col gap-1 pl-5">
        <li>After Start, real orders go to the broker with the money of the clients.</li>
        <li>The pretend positions of TEST are cleared. Every client starts with nothing.</li>
        <li>Until a log in has one real order that proves how the broker counts, only one lot goes out through it at a time.</li>
      </ul>
      <div className="w-[240px]">
        <TextField label={`Type ${TYPED} to go on`} value={typed} onChange={setTyped} error={fields.typed} autoComplete="off" autoFocus />
      </div>
      <Refusal error={refusal} title="The app was not switched" />
    </AppDialog>
  )
}

export function ModePart() {
  const run = useQuery(runQuery).data
  const may = useMe().may.includes('change_settings')
  const canSave = useCanSave()
  const [isAsked, setAsked] = useState(false)
  if (!run) return null
  const isLive = run.mode === 'live'
  const isStopped = run.run === 'stopped'
  const close = () => setAsked(false)
  return (
    <SettingsPart title="TEST or LIVE" about="For the whole app. It is shown at the top of every page.">
      <div className="flex flex-wrap items-center gap-3">
        <ModeBadge mode={run.mode} />
        <span className="min-w-0 flex-1">{isLive ? 'Real orders go to the broker.' : 'Orders are pretend. Nothing goes to the broker.'}</span>
        {may && (
          <AppButton kind={isLive ? 'outline' : 'danger'} disabled={!isStopped || !canSave} onClick={() => setAsked(true)}>
            {isLive ? 'Switch to TEST' : 'Switch to LIVE'}
          </AppButton>
        )}
      </div>
      {may && !isStopped && <Hint>Stop mirroring first.</Hint>}
      {isAsked && !isLive && <ToLiveDialog onClose={close} />}
      {isAsked && isLive && (
        <AskDialog title="Switch the app to TEST?" about="For all masters and all clients." action="Switch to TEST now" kind="primary" onAction={() => mirroring.switchMode('test', '')} onClose={close}>
          <p>From then on orders are pretend and nothing goes to the broker. It works only when no client holds a position from LIVE.</p>
        </AskDialog>
      )}
    </SettingsPart>
  )
}
