// The Accounts page: the XTS log ins, and the clients that trade through them.
import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { PlusIcon } from 'lucide-react'
import { markTone, StateBadge } from '@/components/app/badges'
import { PlainMark } from '@/components/app/broker-key'
import { AppButton } from '@/components/app/button'
import { AskDialog } from '@/components/app/dialog'
import { Banner, Refusal } from '@/components/app/note'
import { Num } from '@/components/app/numbers'
import { Loading, Nothing, PageHead, Panel, TitledPanel } from '@/components/app/page'
import { DataTable, SearchBox, type Column } from '@/components/app/table'
import { Switch } from '@/components/ui/switch'
import { useSubmit } from '@/hooks/use-submit'
import { useToday } from '@/hooks/use-today'
import { engine } from '@/lib/engine/api'
import { useCanSave, useMe } from '@/lib/engine/live'
import { mirroringQuery } from '@/lib/engine/mirroring'
import { accountsQuery, mastersQuery } from '@/lib/engine/queries'
import type { AccountsNotice, AccountsView, ClientView, ClientListCheck, LogInView, MasterView } from '@/lib/engine/types'
import { count, fmtDayTime, fmtHm, fmtTime, istDay, rupees } from '@/lib/format'
import { toastDone, toastFailure } from '@/lib/toast'
import { AfterRestore } from './AfterRestore'
import { ClientDialog } from './ClientDialog'
import { ClientListDialog } from './ClientListDialog'
import { LogInDialog } from './LogInDialog'
import { byMaster, findClients, kindWords, noticeWords } from './words'

type Open = { dialog: 'log_in'; logIn?: LogInView } | { dialog: 'client'; client?: ClientView; under?: number } | { dialog: 'list'; first: Promise<ClientListCheck | null> }

function Two({ first, second }: { first: React.ReactNode; second: React.ReactNode }) {
  return (
    <div>
      <strong className="font-medium">{first}</strong>
      <div className="text-2xs leading-4 text-muted-foreground">{second}</div>
    </div>
  )
}

/** A press that logs in or out: it can take some seconds, and only its own button waits. */
function LogButton({ logIn, isPressing }: { logIn: LogInView; isPressing: boolean }) {
  const canSave = useCanSave()
  const { busy, run } = useSubmit()
  const { id, name, is_logged_in: isIn } = logIn
  const isTaken = logIn.state.light === 'bad'
  const press = () =>
    void run(() =>
      (isIn ? engine.logOutOfXts(id) : engine.logInToXts(id)).catch((e: unknown) =>
        toastFailure(isIn ? `${name} was not logged out` : `${name} was not logged in`, e),
      ),
    )
  return (
    <AppButton size="small" kind={isTaken ? 'primary' : 'outline'} busy={busy} disabled={!canSave || isPressing} aria-label={`${isIn ? 'Log out' : 'Log in'} ${name}`} onClick={press}>
      {isIn ? 'Log out' : 'Log in'}
    </AppButton>
  )
}

function LogIns({ logIns, may, maySet, isPressing, onOpen }: { logIns: LogInView[]; may: boolean; maySet: boolean; isPressing: boolean; onOpen: (open: Open) => void }) {
  const canSave = useCanSave()
  const today = useToday()
  const time = (at: string | null) => at && <Num>{istDay(at) === today ? fmtTime(at) : fmtDayTime(at)}</Num>
  const columns: Column<LogInView>[] = [
    { id: 'name', head: 'Log in', cell: (l) => <Two first={<>{l.name} {!l.is_encrypted && <PlainMark />}</>} second={l.user_id} /> },
    { id: 'kind', head: 'Kind', cell: kindWords },
    { id: 'clients', head: 'Clients here', right: true, cell: (l) => <Num>{l.clients_here}</Num> },
    { id: 'state', head: 'State', cell: (l) => <StateBadge tone={markTone(l.state)}>{l.state.words}</StateBadge> },
    { id: 'since', head: 'Since (IST)', cell: (l) => time(l.since) },
    { id: 'answer', head: 'Last answer (IST)', cell: (l) => time(l.last_answer) },
    {
      id: 'buttons',
      head: '',
      cell: (l) => (
        <div className="flex justify-end gap-1.5">
          <LogButton logIn={l} isPressing={isPressing} />
          {maySet && (
            <AppButton size="small" disabled={!canSave} aria-label={`Change the log in ${l.name}`} onClick={() => onOpen({ dialog: 'log_in', logIn: l })}>
              Change
            </AppButton>
          )}
        </div>
      ),
    },
  ]
  return (
    <TitledPanel
      title="XTS log ins"
      about="Each key allows one log in at a time."
      end={
        maySet && (
          <AppButton size="small" disabled={!canSave} onClick={() => onOpen({ dialog: 'log_in' })}>
            <PlusIcon />
            Add log in
          </AppButton>
        )
      }
    >
      <DataTable label="XTS log ins" columns={may ? columns : columns.slice(0, -1)} rows={logIns} rowKey={(l) => l.id} minWidth={860} />
    </TitledPanel>
  )
}

function Funds({ client }: { client: ClientView }) {
  const { funds, funds_problem: problem } = client
  if (!funds) return <span className="text-muted-foreground" title={problem ?? undefined}>{problem ? 'Not known' : ''}</span>
  if (funds.is_old || problem) {
    return (
      <span className="text-muted-foreground" title={problem ?? undefined}>
        <Num>{rupees(funds.available)}</Num>
        <div className="text-[0.6875rem] leading-[14px]">at {fmtHm(funds.at)} IST</div>
      </span>
    )
  }
  if (!funds.is_low) return <Num>{rupees(funds.available)}</Num>
  return (
    <span className="inline-flex items-center gap-1">
      <Num className="text-warning">{rupees(funds.available)}</Num>
      <StateBadge tone="warning">Low</StateBadge>
    </span>
  )
}

/** The client list as an Excel file. Loading shows first what each row would do. */
function ListButtons({ isEmpty, maySet, onLoad }: { isEmpty: boolean; maySet: boolean; onLoad: () => void }) {
  const canSave = useCanSave()
  const saving = useSubmit()
  const save = () =>
    void saving.run(async () => {
      try {
        const file = await engine.saveClientList(isEmpty)
        if (file) toastDone(`Saved ${file}`, 'It never holds a key.')
      } catch (e) {
        toastFailure('The list was not saved', e)
      }
    })
  return (
    <>
      <AppButton size="small" busy={saving.busy} disabled={!canSave} onClick={save}>
        {isEmpty ? 'Save an empty list' : 'Save list'}
      </AppButton>
      {maySet && (
        <AppButton size="small" disabled={!canSave} onClick={onLoad}>
          Load list
        </AppButton>
      )}
    </>
  )
}

function Clients({ clients, masters, maySet, onOpen }: { clients: ClientView[]; masters: MasterView[]; maySet: boolean; onOpen: (open: Open) => void }) {
  const canSave = useCanSave()
  const [text, setText] = useState('')
  const found = findClients(clients, text)
  const results = useQuery(mirroringQuery).data?.clients
  const holds = (client: ClientView) => results?.find((r) => r.id === client.id)?.holds ?? 0
  const [turningOff, setTurningOff] = useState<ClientView | null>(null)
  const flip = (client: ClientView, on: boolean) => {
    if (!on && holds(client) > 0) return setTurningOff(client)
    void engine.switchClient(client.id, on).catch((e: unknown) => toastFailure(`${client.name} was not switched ${on ? 'on' : 'off'}`, e))
  }
  const columns: Column<ClientView>[] = [
    { id: 'client', head: 'Client', cell: (c) => <Two first={c.name} second={c.account} /> },
    {
      id: 'mirror',
      head: 'Mirror',
      cell: (c) => (
        <span className="inline-flex items-center gap-2">
          <Switch checked={c.is_on} disabled={!maySet || !canSave} onCheckedChange={(on) => flip(c, on)} aria-label={`Mirror for ${c.name}`} />
          {c.is_on ? 'On' : 'Off'}
        </span>
      ),
    },
    { id: 'state', head: 'State', cell: (c) => <StateBadge tone={markTone(c.state)}>{c.state.words}</StateBadge> },
    { id: 'log_in', head: 'Log in', cell: (c) => <span className="text-muted-foreground">{c.log_in}</span> },
    { id: 'size', head: 'Size', right: true, cell: (c) => <Num>{c.size}</Num> },
    { id: 'segments', head: 'Segments', cell: (c) => c.segments },
    { id: 'funds', head: 'Available funds', right: true, cell: (c) => <Funds client={c} /> },
    {
      id: 'buttons',
      head: '',
      right: true,
      cell: (c) => (
        <AppButton size="small" disabled={!canSave} aria-label={`Change ${c.name}`} onClick={() => onOpen({ dialog: 'client', client: c })}>
          Change
        </AppButton>
      ),
    },
  ]
  return (
    <TitledPanel
      title="Clients"
      about="Each client follows one master. 2x means twice that master, in whole lots. Only clients that are on will get trades."
      end={
        <div className="flex flex-wrap items-center gap-1.5">
          <ListButtons isEmpty={clients.length === 0} maySet={maySet} onLoad={() => onOpen({ dialog: 'list', first: engine.checkClientList() })} />
          {clients.length > 0 && <SearchBox label="Find a client" value={text} onChange={setText} className="w-[200px]" />}
        </div>
      }
    >
      {byMaster(found, masters).map(({ master, clients: under }) => (
        <section key={master?.id ?? 'none'} aria-label={master ? `Clients of ${master.name}` : 'Clients without a master'}>
          <div className="flex min-h-9 items-center justify-between gap-2 border-t bg-muted/40 px-4 py-1">
            <h3 className="text-xs font-medium">
              {master?.name ?? 'No master yet'} <span className="font-normal text-muted-foreground">· {master ? count(under.length, 'client') : 'nothing is mirrored for these'}</span>
            </h3>
            {master && maySet && (
              <AppButton size="small" disabled={!canSave} aria-label={`Add a client under ${master.name}`} onClick={() => onOpen({ dialog: 'client', under: master.id })}>
                <PlusIcon />
                Add under it
              </AppButton>
            )}
          </div>
          {under.length > 0 && (
            <DataTable label={master ? `Clients of ${master.name}` : 'Clients without a master'} columns={maySet ? columns : columns.slice(0, -1)} rows={under} rowKey={(c) => c.id} minWidth={940} />
          )}
        </section>
      ))}
      {turningOff && (
        <AskDialog
          title={`Switch off ${turningOff.name}?`}
          about={`This client holds ${count(holds(turningOff), 'position')} from this app. When its master closes them, nothing is sent for this client any more.`}
          action="Switch off"
          width={520}
          onAction={() => engine.switchClient(turningOff.id, false)}
          onClose={() => setTurningOff(null)}
        />
      )}
      {found.length === 0 && (clients.length > 0 || masters.length === 0) && <Nothing>{clients.length > 0 ? 'No client has these words.' : 'No client yet.'}</Nothing>}
    </TitledPanel>
  )
}

function NoLogIn({ maySet, onAdd }: { maySet: boolean; onAdd: () => void }) {
  const canSave = useCanSave()
  return (
    <Panel aria-label="No XTS log in yet" className="flex flex-col items-center gap-2.5 px-5 py-12 text-center">
      <h2 className="text-base font-semibold">No XTS log in yet</h2>
      <p className="max-w-[480px] text-muted-foreground">
        Start with the XTS key that the clients trade through: a dealer’s key for many clients, or a client’s own key. Then add the clients.
      </p>
      {maySet ? (
        <AppButton kind="primary" className="mt-1.5" disabled={!canSave} onClick={onAdd}>
          <PlusIcon />
          Add log in
        </AppButton>
      ) : (
        <p className="pt-1.5 text-muted-foreground">A person with the right “Everything” sets it up.</p>
      )}
    </Panel>
  )
}

function NoticeBanner({ notice, may }: { notice: AccountsNotice; may: boolean }) {
  const canSave = useCanSave()
  const { busy, run } = useSubmit()
  const { tone, title, text } = noticeWords(notice, useToday())
  const again = () => void run(() => engine.logInToXts(notice.id).catch((e: unknown) => toastFailure(`${notice.name} was not logged in`, e)))
  const end = may && notice.about !== 'no_answer' && (
    <AppButton size="small" kind="primary" busy={busy} disabled={!canSave} onClick={again}>
      Log in again
    </AppButton>
  )
  return (
    <Banner tone={tone} title={title} end={end}>
      {text}
    </Banner>
  )
}

function All({ accounts, masters, may, maySet, isPressing, onOpen }: { accounts: AccountsView; masters: MasterView[]; may: boolean; maySet: boolean; isPressing: boolean; onOpen: (open: Open) => void }) {
  return (
    <>
      <AfterRestore notices={accounts.notices} />
      {accounts.notices.map((notice) => (
        <NoticeBanner key={`${notice.about} ${notice.id}`} notice={notice} may={may} />
      ))}
      <LogIns logIns={accounts.log_ins} may={may} maySet={maySet} isPressing={isPressing} onOpen={onOpen} />
      <Clients clients={accounts.clients} masters={masters} maySet={maySet} onOpen={onOpen} />
    </>
  )
}

export function AccountsPage() {
  const me = useMe()
  const canSave = useCanSave()
  const [open, setOpen] = useState<Open | null>(null)
  const all = useSubmit()
  const [pressed, setPressed] = useState<'in' | 'out' | null>(null)
  const { data: accounts, error, isPending, refetch } = useQuery(accountsQuery)
  const masters = useQuery(mastersQuery).data?.masters ?? []
  const [maySet, may] = [me.may.includes('change_settings'), me.may.includes('daily_work')]
  const isSetUp = !!accounts && accounts.log_ins.length > 0
  const close = () => setOpen(null)
  const press = (way: 'in' | 'out') => {
    setPressed(way)
    void all.run(() =>
      (way === 'in' ? engine.logInAll() : engine.logOutAll()).catch((e: unknown) => toastFailure(way === 'in' ? 'Not all are logged in' : 'Not all are logged out', e)),
    )
  }
  return (
    <>
      <PageHead title="Accounts" about="The client accounts, and the XTS log ins they trade through.">
        {isSetUp && may && (
          <>
            <AppButton busy={all.busy && pressed === 'in'} disabled={!canSave || all.busy} onClick={() => press('in')}>
              Log in all
            </AppButton>
            <AppButton busy={all.busy && pressed === 'out'} disabled={!canSave || all.busy} onClick={() => press('out')}>
              Log out all
            </AppButton>
          </>
        )}
        {isSetUp && maySet && (
          <AppButton kind="primary" disabled={!canSave} onClick={() => setOpen({ dialog: 'client' })}>
            <PlusIcon />
            Add client
          </AppButton>
        )}
      </PageHead>
      {canSave && !accounts && <Refusal error={error} title="The accounts could not be read" onRetry={() => void refetch()} />}
      {isPending && <Loading />}
      {accounts && !isSetUp && <NoLogIn maySet={maySet} onAdd={() => setOpen({ dialog: 'log_in' })} />}
      {accounts && isSetUp && <All accounts={accounts} masters={masters} may={may} maySet={maySet} isPressing={all.busy} onOpen={setOpen} />}
      {open?.dialog === 'log_in' && <LogInDialog logIn={open.logIn} onClose={close} />}
      {accounts && open?.dialog === 'client' && <ClientDialog client={open.client} under={open.under} masters={masters} logIns={accounts.log_ins} onClose={close} />}
      {open?.dialog === 'list' && <ClientListDialog first={open.first} onClose={close} />}
    </>
  )
}
