// What the app does when a client reaches a limit, one choice for all clients. Closing without asking is switched on
// only after its own question.
import { useState } from 'react'
import { AskDialog } from '@/components/app/dialog'
import { ChoiceCards } from '@/components/app/fields'
import { TitledPanel } from '@/components/app/page'
import { useCanSave } from '@/lib/engine/live'
import { riskCalls, type RiskView } from '@/lib/engine/risk'
import { toastFailure } from '@/lib/toast'

type AtLimit = RiskView['at_limit']

function CloseAtLimitDialog({ version, isLive, onClose }: { version: number; isLive: boolean; onClose: () => void }) {
  return (
    <AskDialog
      title="Close positions without asking from now on?"
      about="This counts for all clients, for the loss limit and the profit limit."
      action="Yes, close at the limit"
      width={520}
      onAction={() => riskCalls.saveAtLimit(true, version)}
      onClose={onClose}
    >
      <ul className="flex list-disc flex-col gap-[5px] pl-[18px]">
        <li>
          When a client reaches a limit, the app sends {isLive ? 'real' : 'pretend'} orders at once and closes everything it opened for that
          client.{!isLive && ' In LIVE they are real orders.'}
        </li>
        <li>Positions the client opened on their own stay.</li>
        <li>When the result is not known, nothing is closed.</li>
        <li>A position that cannot be closed is shown as a problem, for you to close by hand.</li>
      </ul>
    </AskDialog>
  )
}

export function AtLimitPanel({ atLimit, isLive, maySet }: { atLimit: AtLimit; isLive: boolean; maySet: boolean }) {
  const canSave = useCanSave()
  const [asked, setAsked] = useState<number | null>(null)
  const stopOnly = () =>
    void riskCalls.saveAtLimit(false, atLimit.version).catch((e: unknown) => toastFailure('The choice was not saved', e))
  return (
    <TitledPanel title="When a limit is reached" about="For all clients. Exits are mirrored in both cases.">
      <div className="px-4 pb-4 [&_legend]:sr-only">
        <ChoiceCards
          legend="When a limit is reached"
          value={atLimit.closes ? 'close' : 'stop'}
          onChange={(choice) => (choice === 'close' ? setAsked(atLimit.version) : stopOnly())}
          disabled={!maySet || !canSave}
          choices={[
            { value: 'stop', words: 'Stop new trades', about: 'Orders that would open or add stop, and those still waiting are cancelled. Open positions stay.' },
            { value: 'close', words: 'Stop new trades and close', about: 'The same, and orders close at once everything the app opened for that client, without asking.' },
          ]}
        />
      </div>
      {asked !== null && <CloseAtLimitDialog version={asked} isLive={isLive} onClose={() => setAsked(null)} />}
    </TitledPanel>
  )
}
