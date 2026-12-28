// Adds or changes a client: the account at the broker, the size and what is mirrored. A new account is saved only after a
// test that the broker answered.
import { useState } from 'react'
import { AppButton } from '@/components/app/button'
import { AppDialog, AskDialog } from '@/components/app/dialog'
import { ChoiceCards, SelectField, TextField, Tick, TickRow } from '@/components/app/fields'
import { Banner, Refusal } from '@/components/app/note'
import { useSubmit } from '@/hooks/use-submit'
import { engine } from '@/lib/engine/api'
import { useCanSave } from '@/lib/engine/live'
import type { ClientDraft, ClientTest, ClientView, LogInView, MasterView, Product } from '@/lib/engine/types'
import { SEGMENTS } from '@/lib/engine/words'
import { rupees } from '@/lib/format'
import { accountOf, asTyped, newClient, PRODUCTS } from './words'

const testWords = (test: ClientTest): string =>
  test.available === null ? `${test.funds_problem ?? 'The funds are not known.'} No order was sent.` : `Available funds: ${rupees(test.available)}. No order was sent.`

export function DeleteClientDialog({ client, onDeleted, onClose }: { client: ClientView; onDeleted: () => void; onClose: () => void }) {
  return (
    <AskDialog
      title={`Delete ${client.name} (${client.account})?`}
      about="The app will no longer mirror anything for this client."
      action="Delete the client"
      width={520}
      onAction={async () => {
        await engine.deleteClient(client.id, client.draft.version ?? 0)
        onDeleted()
      }}
      onClose={onClose}
    >
      <ul className="flex list-disc flex-col gap-[3px] pl-[18px]">
        <li>The client holds nothing from this app, so it can be deleted.</li>
        <li>Nothing changes at the broker.</li>
        <li>All earlier records stay.</li>
      </ul>
    </AskDialog>
  )
}

export type ClientDialogProps = {
  client?: ClientView
  /** The master that a new client goes under. */
  under?: number
  masters: MasterView[]
  logIns: LogInView[]
  onClose: () => void
}

export function ClientDialog({ client, under, masters, logIns, onClose }: ClientDialogProps) {
  const canSave = useCanSave()
  // The values the dialog opened with: a change by someone else meanwhile is refused by the engine, never written over.
  const [seen] = useState(client)
  const [first] = useState<ClientDraft>(() => (seen ? asTyped(seen.draft) : newClient(logIns[0]?.id ?? 0, under ?? (masters.length === 1 ? (masters[0]?.id ?? null) : null))))
  const [draft, setDraft] = useState(first)
  const [tested, setTested] = useState<{ of: string; answer: ClientTest } | null>(null)
  const [isDeleting, setIsDeleting] = useState(false)
  const testing = useSubmit()
  const saving = useSubmit()
  const set = (change: Partial<ClientDraft>) => setDraft((now) => ({ ...now, ...change }))

  const account = accountOf(draft)
  const answer = tested?.of === account ? tested.answer : null
  const isSameAccount = !!seen && account === accountOf(first)
  const isChanged = JSON.stringify(draft) !== JSON.stringify(first)
  const isBusy = testing.busy || saving.busy
  const maySave = canSave && !testing.busy && isChanged && (isSameAccount || answer !== null)
  const test = () => {
    saving.clear()
    void testing.run(async () => {
      setTested(null)
      setTested({ of: account, answer: await engine.testClient(draft) })
    })
  }
  const save = async () => {
    testing.clear()
    if (await saving.run(() => engine.saveClient(draft))) onClose()
  }
  const fields = { ...testing.fields, ...saving.fields }
  const isTimes = draft.size_kind === 'times'
  const isDealer = logIns.find((l) => l.id === draft.log_in_id)?.kind === 'dealer'

  if (seen && isDeleting) return <DeleteClientDialog client={seen} onDeleted={onClose} onClose={() => setIsDeleting(false)} />
  return (
    <AppDialog
      title={seen ? `Change ${seen.name} (${seen.account})` : 'Add a client'}
      about={seen ? 'The next trade of the master is mirrored with the new values.' : 'A new client starts switched off. You switch it on when you are ready.'}
      width={780}
      busy={isBusy}
      onClose={onClose}
      onSubmit={() => (maySave ? void save() : canSave && test())}
      buttons={
        <>
          {seen && (
            <AppButton kind="danger" className="mr-auto" disabled={!canSave || isBusy} onClick={() => setIsDeleting(true)}>
              Delete
            </AppButton>
          )}
          <AppButton kind="quiet" disabled={isBusy} onClick={onClose}>
            Cancel
          </AppButton>
          <AppButton kind={maySave ? 'outline' : 'primary'} busy={testing.busy} disabled={!canSave || saving.busy} onClick={test}>
            Test
          </AppButton>
          <AppButton type="submit" kind={maySave ? 'primary' : 'outline'} busy={saving.busy} disabled={!maySave}>
            Save
          </AppButton>
        </>
      }
    >
      <div className="grid grid-cols-3 items-start gap-3">
        <TextField label="Name" value={draft.name} onChange={(name) => set({ name })} error={fields.name} autoFocus />
        <TextField
          label="Client code"
          value={draft.is_pro ? '' : draft.code}
          onChange={(code) => set({ code })}
          disabled={draft.is_pro}
          hint={draft.is_pro ? 'The PRO account has no code' : 'As the broker writes it'}
          error={fields.code}
        />
        <SelectField
          label="Log in"
          value={String(draft.log_in_id)}
          onChange={(id) => set({ log_in_id: Number(id) })}
          choices={logIns.map((l) => ({ value: String(l.id), words: l.name }))}
          error={fields.log_in_id}
        />
      </div>
      <SelectField
        label="Master"
        value={draft.master_id === null ? 'none' : String(draft.master_id)}
        onChange={(id) => set({ master_id: id === 'none' ? null : Number(id) })}
        choices={[{ value: 'none', words: 'No master yet' }, ...masters.map((m) => ({ value: String(m.id), words: m.name }))]}
        error={fields.master_id}
      />
      <ChoiceCards
        legend="Account"
        beside
        value={draft.is_pro ? 'pro' : 'client'}
        onChange={(kind) => set({ is_pro: kind === 'pro' })}
        choices={[
          { value: 'client', words: 'Client account', about: 'Orders carry the client code' },
          { value: 'pro', words: 'PRO account', about: isDealer || draft.is_pro ? 'The dealer’s own account' : 'Only with the log in of a dealer' },
        ]}
      />
      <div className="grid grid-cols-4 items-start gap-3">
        <SelectField
          label="Size"
          value={draft.size_kind}
          onChange={(size_kind) => set({ size_kind, size: '1' })}
          choices={[
            { value: 'times', words: 'Times the master' },
            { value: 'fixed_lots', words: 'Fixed lots' },
          ]}
        />
        <TextField
          label={isTimes ? 'Times' : 'Lots'}
          value={draft.size}
          onChange={(size) => set({ size })}
          hint={isTimes ? '0.25 to 5' : 'For each trade of the master'}
          inputMode="decimal"
          error={fields.size}
        />
        <SelectField
          label="Rounding"
          value={draft.rounding}
          onChange={(rounding) => set({ rounding })}
          disabled={!isTimes}
          choices={[
            { value: 'down', words: 'Down' },
            { value: 'nearest', words: 'To the nearest lot' },
          ]}
        />
        <div className="flex h-9 items-center self-start pt-[46px] pb-3">
          <Tick words="At least one lot" checked={draft.at_least_one_lot} disabled={!isTimes} onChange={(at_least_one_lot) => set({ at_least_one_lot })} />
        </div>
      </div>
      <div className="grid grid-cols-2 items-start gap-3">
        <TickRow legend="Segments" value={draft.segments} onChange={(segments) => set({ segments })} choices={SEGMENTS} error={fields.segments} />
        <TickRow legend="Products of the master" value={draft.products} onChange={(products) => set({ products })} choices={PRODUCTS} error={fields.products} />
      </div>
      <div className="grid grid-cols-4 items-start gap-3">
        <SelectField<Product | 'same'>
          label="Trade as"
          value={draft.other_product ?? 'same'}
          onChange={(product) => set({ other_product: product === 'same' ? null : product })}
          choices={[{ value: 'same', words: 'The same product' }, ...PRODUCTS]}
          error={fields.other_product}
        />
        <TextField label="Largest position" value={draft.largest_position} onChange={(largest_position) => set({ largest_position })} hint="Units in one contract" placeholder="No limit" inputMode="numeric" error={fields.largest_position} />
        <TextField label="Largest order" value={draft.largest_order} onChange={(largest_order) => set({ largest_order })} hint="Units; more is split" placeholder="No limit" inputMode="numeric" error={fields.largest_order} />
        <TextField label="Funds are low below" value={draft.low_funds} onChange={(low_funds) => set({ low_funds })} hint="Only a warning" inputMode="decimal" error={fields.low_funds} />
      </div>
      {answer && (
        <Banner tone="ok" title={`${answer.account === '*****' ? 'The PRO account' : answer.account} belongs to this log in`}>
          {testWords(answer)}
        </Banner>
      )}
      <Refusal error={testing.refusal} title="The client was not tested" />
      <Refusal error={saving.refusal} title="The client was not saved" />
    </AppDialog>
  )
}
