// Settings, Office PCs (part 10): whether other PCs of the office may open the app, and which ones. Everybody can look;
// an admin changes it at the main PC.
import { useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { StateBadge } from '@/components/app/badges'
import { AppButton } from '@/components/app/button'
import { AskDialog } from '@/components/app/dialog'
import { TextField } from '@/components/app/fields'
import { Banner, Refusal } from '@/components/app/note'
import { Num } from '@/components/app/numbers'
import { Loading } from '@/components/app/page'
import { DataTable, type Column } from '@/components/app/table'
import { Switch } from '@/components/ui/switch'
import { useNow } from '@/hooks/use-now'
import { useSubmit } from '@/hooks/use-submit'
import { useToday } from '@/hooks/use-today'
import { useCanSave, useMe } from '@/lib/engine/live'
import { office, officeQuery, type ListedPc, type OfficeView } from '@/lib/engine/office'
import { fmtWhen } from '@/lib/format'
import { cn } from '@/lib/utils'
import { AddPcDialog } from './AddPcDialog'
import { addressesOf, codeWords, stateOf } from './office'
import { Facts, HeadButtons, Hint, SettingsPart } from './parts'

export function OfficePcsSection() {
  const view = useQuery(officeQuery)
  if (!view.data) return view.error ? <div className="p-4"><Refusal error={view.error} title="The office PCs could not be read" onRetry={() => void view.refetch()} /></div> : <Loading />
  return <All view={view.data} />
}

type Open = { dialog: 'add' } | { dialog: 'off' } | { dialog: 'remove'; pc: ListedPc }

function All({ view }: { view: OfficeView }) {
  const queries = useQueryClient()
  const canSave = useCanSave()
  const mayChange = useMe().may.includes('change_settings') && view.is_main_pc
  const [open, setOpen] = useState<Open | null>(null)
  const { busy, refusal, run } = useSubmit()
  const show = (next: OfficeView) => queries.setQueryData(officeQuery.queryKey, next)
  const off = !mayChange || !canSave || busy
  const flip = (on: boolean) => (on ? void run(async () => show(await office.switch(true))) : setOpen({ dialog: 'off' }))
  return (
    <>
      {mayChange && view.is_on && (
        <HeadButtons>
          <AppButton kind="primary" disabled={off} onClick={() => setOpen({ dialog: 'add' })}>
            Add an office PC
          </AppButton>
        </HeadButtons>
      )}
      {(view.trouble || !view.is_main_pc || refusal !== null) && (
        <div className="grid gap-2.5 border-b p-3.5">
          {!view.is_main_pc && (
            <Banner tone="neutral" title="This is changed at the main PC">
              Here you see which office PCs there are. An admin adds and removes them at the main PC.
            </Banner>
          )}
          {view.trouble && (
            <Banner tone="bad" title="No office PC gets in now">
              {view.trouble}
            </Banner>
          )}
          <Refusal error={refusal} title="Nothing was changed" />
        </div>
      )}
      <SettingsPart title="Office PCs" about="Other PCs of the office open the app, each person with their own user. Everything between the PCs is encrypted.">
        <label className="flex min-h-7 items-center gap-2">
          <Switch checked={view.is_on} disabled={off} onCheckedChange={flip} aria-label="Let office PCs in" />
          {view.is_on ? 'Office PCs are let in' : 'Off: only this main PC'}
        </label>
        <Hint>
          Only PCs of this office network get in, and only those that an admin added with a code. When Windows asks whether the app may be reached in
          the network, allow it for private networks.
        </Hint>
      </SettingsPart>
      <SettingsPart title="How an office PC finds the main PC" about="Type the name or one of the addresses on the office PC.">
        <Facts
          items={[
            { name: 'Name', value: view.pc_name ? <Num>{addressesOf([view.pc_name], view.port)[0]}</Num> : 'Windows did not say it' },
            {
              name: view.addresses.length === 1 ? 'Address' : 'Addresses',
              value: view.addresses.length > 0 ? <Num>{addressesOf(view.addresses, view.port).join(', ')}</Num> : 'It is in no office network now',
            },
          ]}
        />
        {/* A port that was saved starts the form again. */}
        <Port key={view.version} view={view} off={off} onSaved={show} />
      </SettingsPart>
      <OfficePcList view={view} onRemove={mayChange ? (pc) => setOpen({ dialog: 'remove', pc }) : undefined} off={off} onView={show} />
      {open?.dialog === 'add' && <AddPcDialog view={view} onClose={() => setOpen(null)} />}
      {open?.dialog === 'off' && (
        <AskDialog
          title="Let office PCs in no more?"
          about="Every office PC is out at once, and whoever is logged in there is logged out. Mirroring goes on. When you switch it on again, the same PCs get in without a new code."
          action="Switch off"
          keep="Keep them in"
          onAction={async () => show(await office.switch(false))}
          onClose={() => setOpen(null)}
        />
      )}
      {open?.dialog === 'remove' && (
        <AskDialog
          title={`Remove ${open.pc.name}?`}
          about={`It is out at once${open.pc.user ? `, and ${open.pc.user} is logged out there` : ''}. To come back it needs a new code.`}
          action="Remove"
          onAction={async () => show(await office.remove(open.pc.id))}
          onClose={() => setOpen(null)}
        />
      )}
    </>
  )
}

function Port({ view, off, onSaved }: { view: OfficeView; off: boolean; onSaved: (view: OfficeView) => void }) {
  const [port, setPort] = useState(String(view.port))
  const { busy, refusal, fields, run } = useSubmit()
  const isChanged = port.trim() !== String(view.port)
  const save = () => isChanged && void run(async () => onSaved(await office.savePort(port, view.version)))
  return (
    <form
      className="grid gap-2"
      onSubmit={(e) => {
        e.preventDefault()
        save()
      }}
    >
      <div className="flex max-w-[420px] items-start gap-2">
        <TextField
          label="Port"
          inputMode="numeric"
          value={port}
          onChange={setPort}
          hint="Change it only when another program needs this one. Then each office PC needs the address with the new port"
          error={fields.port}
          disabled={off || busy}
        />
        <AppButton type="submit" className="mt-[23px] h-9" busy={busy} disabled={off || !isChanged}>
          Save port
        </AppButton>
      </div>
      <Refusal error={refusal} title="The port was not changed" />
    </form>
  )
}

function OpenCode({ code, off, onView }: { code: { name: string; until: string }; off: boolean; onView: (view: OfficeView) => void }) {
  const now = useNow(1000)
  const { busy, refusal, run } = useSubmit()
  const words = codeWords(code.until, now)
  if (!words) return null
  return (
    <div className="grid gap-2 px-[18px] pt-4">
      <Banner
        tone="warning"
        title={`A connection code is open for ${code.name}`}
        end={
          !off && (
            <AppButton size="small" busy={busy} onClick={() => void run(async () => onView(await office.cancelCode()))}>
              Cancel the code
            </AppButton>
          )
        }
      >
        {words}. It lets one PC in, once.
      </Banner>
      <Refusal error={refusal} />
    </div>
  )
}

function OfficePcList({ view, onRemove, off, onView }: { view: OfficeView; onRemove?: (pc: ListedPc) => void; off: boolean; onView: (view: OfficeView) => void }) {
  const today = useToday()
  const columns: Column<ListedPc>[] = [
    {
      id: 'name',
      head: 'PC',
      cell: (pc) => (
        <span className="font-medium">
          {pc.name}
          {pc.is_this_one && <span className="font-normal text-muted-foreground"> (this PC)</span>}
        </span>
      ),
    },
    { id: 'state', head: 'State', cell: (pc) => <StateBadge tone={pc.is_connected ? 'ok' : 'neutral'}>{stateOf(pc)}</StateBadge> },
    { id: 'user', head: 'Logged in', cell: (pc) => pc.user ?? <span className="text-muted-foreground">Nobody</span> },
    { id: 'address', head: 'Address', cell: (pc) => pc.address && <Num>{pc.address}</Num> },
    { id: 'seen', head: 'Last seen', cell: (pc) => (pc.is_connected ? 'Now' : <Num>{fmtWhen(pc.last_seen_at, today)}</Num>) },
    {
      id: 'added',
      head: 'Added',
      cell: (pc) => (
        <>
          <Num>{fmtWhen(pc.added_at, today)}</Num> by {pc.added_by}
        </>
      ),
    },
    {
      id: 'buttons',
      head: '',
      cell: (pc) => (
        <div className="flex justify-end">
          <AppButton size="small" disabled={off} aria-label={`Remove ${pc.name}`} onClick={() => onRemove?.(pc)}>
            Remove
          </AppButton>
        </div>
      ),
    },
  ]
  return (
    <section aria-label="The office PCs" className="pb-1">
      {view.code && <OpenCode code={view.code} off={!onRemove} onView={onView} />}
      {view.pcs.length === 0 ? (
        <p className="px-[18px] py-6 text-center text-muted-foreground">
          {view.is_on ? 'No office PC yet. Add one, and type its code there.' : 'No office PC yet.'}
        </p>
      ) : (
        <div className={cn(view.code ? 'pt-4' : '-mt-px')}>
          <DataTable label="Office PCs" columns={onRemove ? columns : columns.slice(0, -1)} rows={view.pcs} rowKey={(pc) => pc.id} minWidth={820} />
        </div>
      )}
    </section>
  )
}
