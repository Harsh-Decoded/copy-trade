// Sets the XTS account of a master up, or changes it. It can be saved only after a test read of exactly what is filled in.
import { useId, useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import { FileTextIcon } from 'lucide-react'
import { AppButton } from '@/components/app/button'
import { AppDialog } from '@/components/app/dialog'
import { SelectField, TextField, TickRow } from '@/components/app/fields'
import { Banner, Refusal } from '@/components/app/note'
import { useSubmit } from '@/hooks/use-submit'
import { accountCodesQuery, accountSource, type AccountDraft, type AccountRead, type AccountSource } from '@/lib/engine/account-source'
import { useCanSave } from '@/lib/engine/live'
import { accountsQuery } from '@/lib/engine/queries'
import type { Segment } from '@/lib/engine/types'
import { SEGMENTS } from '@/lib/engine/words'
import { useChosenMaster } from '../chosen'
import { AccountReadDialog } from './AccountReadDialog'
import { draftKey } from './words'

type Props = { saved: AccountSource | null; inTheWay: string | null; onClose: () => void }

export function AccountDialog({ saved, inTheWay, onClose }: Props) {
  const master = useChosenMaster()
  const canChange = useCanSave()
  const listId = useId()
  // The values the dialog opened with: a change by someone else meanwhile is refused by the engine, never written over.
  const [before] = useState(saved)
  const [pickedLogIn, setPickedLogIn] = useState<number | null>(before?.log_in_id ?? null)
  const [typed, setTyped] = useState<string | null>(before?.account ?? null)
  const [segments, setSegments] = useState<Segment[]>(before?.chosen ?? SEGMENTS.map((s) => s.value))
  const [read, setRead] = useState<{ of: string; result: AccountRead } | null>(null)
  const [showsRead, setShowsRead] = useState(false)
  const reading = useSubmit()
  const saving = useSubmit()
  const accounts = useQuery(accountsQuery)
  const logIns = accounts.data?.log_ins ?? []
  const logIn = pickedLogIn ?? logIns[0]?.id ?? null
  const codes = useQuery(accountCodesQuery(logIn)).data ?? []
  // The key of one client reads that one account.
  const account = typed ?? (codes.length === 1 ? codes[0]! : '')
  const draft: AccountDraft = { log_in_id: logIn ?? 0, account, segments, version: before?.version ?? null }
  const isTested = read?.of === draftKey(draft)
  const isOther = before !== null && account.trim().toUpperCase() !== before.account
  const isLess = isOther || (before?.chosen.some((segment) => !segments.includes(segment)) ?? false)
  const stop = isLess ? inTheWay : null
  const canSave = canChange && stop === null

  const testRead = async () => {
    saving.clear()
    if (await reading.run(async () => setRead({ of: draftKey(draft), result: await accountSource.testRead(master, draft) }))) setShowsRead(true)
  }
  const save = async () => {
    if (!isTested || !canSave) return
    if (await saving.run(() => accountSource.save(master, draft))) onClose()
    // Why it was refused stands beside the fields.
    else setShowsRead(false)
  }

  if (showsRead && read) {
    return (
      <AccountReadDialog
        read={read.result}
        busy={saving.busy}
        onBack={() => setShowsRead(false)}
        action={
          <AppButton kind="primary" busy={saving.busy} disabled={!isTested || !canSave} onClick={() => void save()}>
            {before ? 'Save and read on' : 'Save and start reading'}
          </AppButton>
        }
      />
    )
  }
  const wrong = { ...reading.fields, ...saving.fields }
  const isBusy = reading.busy || saving.busy
  return (
    <AppDialog
      title="XTS account"
      about="The account whose trades are mirrored, and the log in that reads it."
      width={640}
      busy={isBusy}
      onClose={onClose}
      onSubmit={() => canChange && logIn !== null && void testRead()}
      buttons={
        <>
          {!isTested && <span className="mr-auto self-center text-2xs text-muted-foreground">Save is possible after a test read</span>}
          <AppButton kind="quiet" disabled={isBusy} onClick={onClose}>
            Cancel
          </AppButton>
          <AppButton busy={saving.busy} disabled={!isTested || !canSave || reading.busy} onClick={() => void save()}>
            Save
          </AppButton>
          <AppButton type="submit" kind="primary" busy={reading.busy} disabled={!canChange || saving.busy || logIn === null}>
            <FileTextIcon />
            Test read
          </AppButton>
        </>
      }
    >
      <Refusal error={reading.refusal} title="The test read was not done" />
      <Refusal error={saving.refusal} title="The account was not saved" />
      {accounts.data && logIns.length === 0 && (
        <Banner
          tone="warning"
          title="There is no XTS log in yet"
          end={
            <AppButton size="small" nativeButton={false} render={<Link to="/accounts" />}>
              Open Accounts
            </AppButton>
          }
        >
          Add the log in that can read the master on the page Accounts first: the master’s own key, or the dealer’s key.
        </Banner>
      )}
      <div className="grid grid-cols-2 items-start gap-3">
        <SelectField
          label="Log in"
          value={String(logIn ?? '')}
          onChange={(id) => setPickedLogIn(Number(id))}
          disabled={logIns.length === 0}
          choices={logIns.map((l) => ({ value: String(l.id), words: l.is_logged_in ? l.name : `${l.name} (not logged in)` }))}
          error={wrong.log_in_id}
        />
        <TextField
          label="Account code of the master"
          value={account}
          onChange={setTyped}
          list={listId}
          hint={codes.length > 0 ? 'The list offers the accounts of this log in that are not clients' : 'As the broker writes it'}
          error={wrong.account}
          autoFocus
        />
        <datalist id={listId}>
          {codes.map((code) => (
            <option key={code} value={code}>
              {code}
            </option>
          ))}
        </datalist>
      </div>
      <TickRow legend="Segments" value={segments} onChange={setSegments} choices={SEGMENTS} error={wrong.segments} />
      {stop !== null && (
        <Banner tone="warning" title={isOther ? 'The account cannot be changed now' : 'No segment can be taken away now'}>
          {stop}
        </Banner>
      )}
      {isOther && stop === null && (
        <Banner tone="warning" title={`Another account becomes the master instead of ${before.account}`}>
          The trades counted so far stay in the records.
        </Banner>
      )}
      <p className="text-2xs text-muted-foreground">
        The app only reads this account. It never sends, changes or cancels an order for it, and it can never be a client.
      </p>
    </AppDialog>
  )
}
