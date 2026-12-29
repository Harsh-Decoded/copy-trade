// Settings, Mirroring: the rules of every order, the last times for intraday, and how a person hears of a problem.
import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { BellIcon } from 'lucide-react'
import { AppButton } from '@/components/app/button'
import { ChoiceCards, TextField } from '@/components/app/fields'
import { Refusal } from '@/components/app/note'
import { Loading } from '@/components/app/page'
import { Switch } from '@/components/ui/switch'
import { useSubmit } from '@/hooks/use-submit'
import { useCanSave, useMe } from '@/lib/engine/live'
import { mirroring, rulesQuery, type Rules, type RulesView } from '@/lib/engine/mirroring'
import { SEGMENTS } from '@/lib/engine/words'
import { toastFailure } from '@/lib/toast'
import { ModePart } from './ModePart'
import { HeadButtons, SettingsPart } from './parts'

function Way({ name, about, isOn, disabled, onChange }: { name: string; about: string; isOn: boolean; disabled: boolean; onChange: (on: boolean) => void }) {
  return (
    <div className="flex min-h-9 items-center gap-3">
      <div className="min-w-0 flex-1">
        <div className="font-medium">{name}</div>
        <div className="text-2xs text-muted-foreground">{about}</div>
      </div>
      <Switch checked={isOn} disabled={disabled} onCheckedChange={onChange} aria-label={name} />
      <span className="w-6">{isOn ? 'On' : 'Off'}</span>
    </div>
  )
}

const WAYS = [
  { of: 'shows_message', name: 'Message of Windows', about: 'In the corner of the screen, with the name of the problem' },
  { of: 'plays_sound', name: 'Sound', about: 'Once for each red problem' },
  { of: 'also_yellow', name: 'Also for yellow ones', about: 'Missed entries, low funds, a file written again' },
] as const

export function MirroringSection() {
  const view = useQuery(rulesQuery)
  if (view.error && !view.data) {
    return (
      <div className="p-4">
        <Refusal error={view.error} title="The rules could not be read" onRetry={() => void view.refetch()} />
      </div>
    )
  }
  if (!view.data) return <Loading />
  // A newer version saved by someone else starts the form again.
  return <Form key={view.data.now.version} view={view.data} />
}

const isSame = (a: Rules, b: Rules) => (Object.keys(a) as (keyof Rules)[]).every((key) => a[key] === b[key])

function Form({ view: { now, usual } }: { view: RulesView }) {
  const maySet = useMe().may.includes('change_settings')
  const canSave = useCanSave()
  const [draft, setDraft] = useState(now)
  const { busy, refusal, fields, run, clear } = useSubmit()
  const change = (part: Partial<Rules>) => setDraft({ ...draft, ...part })
  const isChanged = !isSame(draft, now)
  const off = !maySet || busy
  const save = () => void run(() => mirroring.saveRules(draft))
  const undo = () => {
    setDraft(now)
    clear()
  }
  const usually = (value: string) => `Usually ${value}`
  const tryIt = () => void mirroring.tryAlert(draft.shows_message, draft.plays_sound).catch((e: unknown) => toastFailure('It could not be tried', e))
  return (
    <>
      {maySet && (
        <HeadButtons>
          <AppButton disabled={!isChanged || busy} onClick={undo}>
            Undo changes
          </AppButton>
          <AppButton kind="primary" busy={busy} disabled={!isChanged || !canSave} onClick={save}>
            Save
          </AppButton>
        </HeadButtons>
      )}
      {refusal ? (
        <div className="px-[18px] pt-4">
          <Refusal error={refusal} title="Nothing was changed" />
        </div>
      ) : null}
      <ModePart />
      <SettingsPart title="Orders" about="For every client. Counts from the next order.">
        <div className="grid grid-cols-3 gap-x-3.5 gap-y-2.5">
          <TextField
            label="Limit, percent past the last price"
            inputMode="decimal"
            value={draft.limit_percent}
            onChange={(limit_percent) => change({ limit_percent })}
            hint={`Last price 100, limit 2: buys up to 102, sells down to 98. ${usually(usual.limit_percent)}`}
            error={fields.limit_percent}
            disabled={off}
          />
          <TextField
            label="Opening orders in a minute"
            inputMode="numeric"
            value={draft.opening_orders}
            onChange={(opening_orders) => change({ opening_orders })}
            hint={`For each client, against a runaway loop. Closing is never held back. ${usually(usual.opening_orders)}`}
            error={fields.opening_orders}
            disabled={off}
          />
          <TextField
            label="An entry waits at most (seconds)"
            inputMode="numeric"
            value={draft.entry_waits}
            onChange={(entry_waits) => change({ entry_waits })}
            hint={`Then it is given up, and the client waits until the master is flat. ${usually(usual.entry_waits)}`}
            error={fields.entry_waits}
            disabled={off}
          />
        </div>
      </SettingsPart>
      <SettingsPart title="After a refused order" about="When the broker or the exchange refuses an order. Exits always go on.">
        <div className="[&_legend]:sr-only">
          <ChoiceCards
            legend="After a refused order"
            value={draft.after_refusal}
            onChange={(after_refusal) => change({ after_refusal })}
            disabled={off}
            choices={[
              { value: 'go_on', words: 'Go on', about: 'The refused order becomes a problem in the list. The next trades are mirrored as usual.' },
              { value: 'stop_client', words: 'Stop new positions of this client', about: 'Until someone presses Allow again on the Dashboard.' },
              { value: 'stop_all', words: 'Stop new positions of all clients', about: 'Until someone presses Allow again on the Dashboard.' },
            ]}
          />
        </div>
      </SettingsPart>
      <SettingsPart title="Last time for intraday (MIS)" about="After it nothing more is sent for MIS; the broker closes these positions. Times are IST.">
        <div className="grid grid-cols-4 gap-x-3.5 gap-y-2.5">
          {SEGMENTS.map(({ value, words }) => {
            const field = `mis_stop_${value}` as const
            return <TextField key={value} label={words} value={draft[field]} onChange={(time) => change({ [field]: time })} hint={usually(usual[field])} error={fields[field]} disabled={off} />
          })}
        </div>
      </SettingsPart>
      <SettingsPart
        title="When something goes wrong"
        about="On the main PC, and on every office PC where somebody is logged in. Also while the window is closed."
        side={
          maySet && (
            <AppButton size="small" className="mt-2" disabled={!draft.shows_message && !draft.plays_sound} onClick={tryIt}>
              <BellIcon />
              Try it
            </AppButton>
          )
        }
      >
        {WAYS.map(({ of, name, about }) => (
          <Way key={of} name={name} about={about} isOn={draft[of]} disabled={off} onChange={(on) => change({ [of]: on })} />
        ))}
      </SettingsPart>
    </>
  )
}
