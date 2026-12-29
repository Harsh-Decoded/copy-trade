// The kill switch: its button in the header of every page, and what every page says while it is on.
import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { OctagonXIcon } from 'lucide-react'
import { AppButton } from '@/components/app/button'
import { AskDialog } from '@/components/app/dialog'
import { Banner } from '@/components/app/note'
import { useToday } from '@/hooks/use-today'
import { useCanSave, useMe } from '@/lib/engine/live'
import { mirroring, runQuery } from '@/lib/engine/mirroring'
import { killWords } from './words'

export function KillSwitch() {
  const run = useQuery(runQuery).data
  const may = useMe().may.includes('daily_work')
  const canSave = useCanSave()
  const [isAsked, setAsked] = useState(false)
  if (!run || run.killed || !may) return null
  return (
    <>
      <AppButton kind="danger" size="small" disabled={!canSave} onClick={() => setAsked(true)}>
        <OctagonXIcon />
        Kill switch
      </AppButton>
      {isAsked && (
        <AskDialog title="Press the kill switch?" about="For all masters and all clients, at once." action="Stop everything now" width={520} onAction={mirroring.kill} onClose={() => setAsked(false)}>
          <ul className="flex list-disc flex-col gap-1 pl-5">
            <li>Mirroring stops. Nothing more is sent for anyone, exits included.</li>
            <li>{run.mode === 'live' ? 'Every order that waits at the broker is cancelled.' : 'Every pretend order that waits is cancelled.'}</li>
            <li>Positions stay open. You can still close them by hand on Positions.</li>
            <li>It stays on, also after a restart, until a person with the right Everything releases it.</li>
          </ul>
        </AskDialog>
      )}
    </>
  )
}

export function KilledBanner() {
  const today = useToday()
  const killed = useQuery(runQuery).data?.killed
  const may = useMe().may.includes('change_settings')
  const canSave = useCanSave()
  const [isAsked, setAsked] = useState(false)
  if (!killed) return null
  return (
    <div className="mr-2 pb-2">
      <Banner
        tone="bad"
        title="The kill switch is on"
        end={
          may && (
            <AppButton size="small" disabled={!canSave} onClick={() => setAsked(true)}>
              Release
            </AppButton>
          )
        }
      >
        {killWords(killed, today)}
      </Banner>
      {isAsked && (
        <AskDialog title="Release the kill switch?" about="Mirroring stays stopped until someone presses Start." action="Release it" kind="primary" onAction={mirroring.release} onClose={() => setAsked(false)}>
          <p>Look first at Positions: what the masters traded meanwhile was not mirrored.</p>
        </AskDialog>
      )}
    </div>
  )
}
