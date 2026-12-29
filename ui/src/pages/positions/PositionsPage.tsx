// The Positions page: every contract of the master beside each of its clients, one client in detail with prices and
// results, and the buttons that put a difference right or close a position.
import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import { AppButton } from '@/components/app/button'
import { Banner, Refusal } from '@/components/app/note'
import { Rupees } from '@/components/app/numbers'
import { Loading, PageHead, Panel } from '@/components/app/page'
import { DownloadButton } from '@/components/downloads/DownloadButton'
import { useSubmit } from '@/hooks/use-submit'
import { useToday } from '@/hooks/use-today'
import { correctionCalls, positionsQuery, type Ask, type ClientPositions, type MasterDifference, type PositionRow, type PositionsView } from '@/lib/engine/corrections'
import { useCanSave, useMe } from '@/lib/engine/live'
import { count, fmtClock } from '@/lib/format'
import { toastFailure } from '@/lib/toast'
import { ClientDetail } from './ClientDetail'
import { ComparePanel } from './ComparePanel'
import { ForgetDialog } from './ForgetDialog'
import { Picker } from './parts'
import { SendDialog } from './SendDialog'
import { TakeOverDialog } from './TakeOverDialog'
import { aboutPage, mayForget } from './words'

type Open =
  | { dialog: 'send'; ask: Ask; one?: { client: ClientPositions; row: PositionRow } }
  | { dialog: 'forget'; client: ClientPositions; row: PositionRow }
  | { dialog: 'take_over'; rows: MasterDifference[] }

/** The clients of every master, not only of the one that is shown. */
const EVERYTHING: Ask = { what: 'close', master_id: null, client_id: null, key: null }

function NotRead({ clients }: { clients: ClientPositions[] }) {
  const lost = clients.flatMap((c) => (c.not_read ? [{ name: c.name, ...c.not_read }] : []))
  if (lost.length === 0) return null
  const since = lost.map((l) => l.since).filter((at) => at !== null).toSorted()[0]
  const who = lost.length === 1 ? lost[0]!.name : count(lost.length, 'client')
  return (
    <Banner
      tone="bad"
      title={`The positions of ${who} cannot be read${since ? ` since ${fmtClock(since)}` : ' yet'}`}
      end={
        <AppButton size="small" nativeButton={false} render={<Link to="/accounts" />}>
          Open Accounts
        </AppButton>
      }
    >
      {[...new Set(lost.map((l) => l.words))].join(' ')} The app does not guess: it shows no difference and sends no correction for{' '}
      {lost.length === 1 ? 'this client' : 'these clients'}.
    </Banner>
  )
}

function MasterDiffers({ differs, may, onLook }: { differs: NonNullable<PositionsView['master_differs']>; may: boolean; onLook: () => void }) {
  return (
    <Banner
      tone="warning"
      title={`The broker counts the master differently in ${count(differs.rows.length, 'contract')}`}
      end={
        may && (
          <AppButton size="small" onClick={onLook}>
            Look
          </AppButton>
        )
      }
    >
      Read at {fmtClock(differs.read_at)} with {differs.log_in}. Until this is settled, clients can be wrong in{' '}
      {differs.rows.length === 1 ? 'this contract' : 'these contracts'}.
    </Banner>
  )
}

function Empty({ view }: { view: PositionsView }) {
  const [title, text] =
    view.masters.length === 0
      ? ['No master yet', 'Choose the master in Master source. Then its positions and those of its clients are compared here.']
      : view.clients.length === 0
        ? ['No client under this master', 'Add a client in Accounts, or put one under this master.']
        : ['Nobody holds a position', `The master and ${view.clients.length === 1 ? 'its client' : `all ${view.clients.length} clients`} are out of every contract.`]
  return (
    <Panel aria-label={title} className="flex flex-col items-center gap-2 px-5 py-12 text-center">
      <h2 className="text-base font-semibold">{title}</h2>
      <p className="max-w-[480px] text-muted-foreground">{text}</p>
    </Panel>
  )
}

export function PositionsPage() {
  const me = useMe()
  const today = useToday()
  const canSave = useCanSave()
  const [master, setMaster] = useState<number | null>(null)
  const { data: view, error, isPending, refetch } = useQuery(positionsQuery(master))
  const [open, setOpen] = useState<Open | null>(null)
  const reading = useSubmit()
  const may = me.may.includes('daily_work')
  const isLive = view?.mode === 'live'
  const masterId = view?.master_id ?? 0
  const readAgain = () => void reading.run(() => correctionCalls.readAgain().catch((e: unknown) => toastFailure('The positions were not read again', e)))
  const ask = (what: Ask['what'], client: ClientPositions | null, key: string | null) => {
    const row = client?.rows.find((r) => r.key === key)
    setOpen({ dialog: 'send', ask: { what, master_id: masterId, client_id: client?.id ?? null, key }, one: client && row ? { client, row } : undefined })
  }
  const isEmpty = view !== undefined && view.rows.length === 0 && view.clients.every((c) => c.rows.length === 0)
  const close = () => setOpen(null)
  const send = open?.dialog === 'send' ? open : null
  return (
    <>
      <PageHead title="Positions" about={aboutPage(view)}>
        {view && !isEmpty && (
          <span className="flex items-center gap-1.5 text-muted-foreground">
            {view.masters.length > 1 ? 'These clients today:' : 'All clients today:'} <Rupees exact={view.total} className="font-medium" />
          </span>
        )}
        {may && isLive && (
          <AppButton busy={reading.busy} onClick={readAgain}>
            Read again
          </AppButton>
        )}
        {may && (
          <AppButton disabled={!canSave || !view?.is_any_open} onClick={() => setOpen({ dialog: 'send', ask: EVERYTHING })}>
            Close all positions
          </AppButton>
        )}
        {!isEmpty && <DownloadButton ticked={['positions']} day={today} />}
      </PageHead>
      {view && view.masters.length > 1 && <Picker label="Master" value={masterId} onChange={setMaster} choices={view.masters} />}
      {view && <NotRead clients={view.clients} />}
      {view?.master_differs && (
        <MasterDiffers differs={view.master_differs} may={may} onLook={() => setOpen({ dialog: 'take_over', rows: view.master_differs!.rows })} />
      )}
      {error && !view && <Refusal error={error} title="The positions could not be read" onRetry={() => void refetch()} />}
      {isPending && (
        <Panel aria-label="Positions">
          <Loading />
        </Panel>
      )}
      {view && isEmpty && <Empty view={view} />}
      {view && !isEmpty && (
        <>
          <ComparePanel view={view} may={may} onAsk={ask} />
          <ClientDetail key={masterId} view={view} may={may} onAsk={ask} onForget={(client, row) => setOpen({ dialog: 'forget', client, row })} />
        </>
      )}
      {send && (
        <SendDialog ask={send.ask} onForget={send.one && mayForget(send.one.row, send.ask.what) ? () => setOpen({ dialog: 'forget', ...send.one! }) : undefined} onClose={close} />
      )}
      {open?.dialog === 'forget' && <ForgetDialog client={open.client} row={open.row} isLive={isLive} onClose={close} />}
      {open?.dialog === 'take_over' && <TakeOverDialog masterId={masterId} rows={open.rows} onClose={close} />}
    </>
  )
}
