// The Master source page: the masters, where the trades of each one come from, whether they are read, and what they say.
import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { ArrowLeftRightIcon, FileTextIcon, FolderIcon, PencilIcon, PlusIcon, UserIcon } from 'lucide-react'
import { AppButton } from '@/components/app/button'
import { Banner, Refusal } from '@/components/app/note'
import { Loading, PageHead, Panel } from '@/components/app/page'
import { engine } from '@/lib/engine/api'
import { useCanSave, useMe } from '@/lib/engine/live'
import { accountsQuery, mastersQuery } from '@/lib/engine/queries'
import type { FileKind, MasterView, Notice, TestRead, WrittenAgain } from '@/lib/engine/types'
import { toastFailure } from '@/lib/toast'
import { AccountButtons } from './account/AccountButtons'
import { AccountCard } from './account/AccountCard'
import { AccountDialogs } from './account/AccountDialogs'
import { AccountNotices } from './account/AccountNotices'
import type { AccountOpen } from './account/open'
import { ChangeMasterDialog } from './ChangeMasterDialog'
import { ChosenMaster, useChosenMaster } from './chosen'
import { CompareDialog } from './CompareDialog'
import { MasterList } from './MasterList'
import { MasterRecords, type RecordsTab } from './MasterRecords'
import { NameDialog } from './NameDialog'
import { SourceCard } from './SourceCard'
import { SourceDialog } from './SourceDialog'
import { TestReadDialog } from './TestReadDialog'
import { KINDS, kindWords, noticeWords, sourceOf } from './words'

/** The page says how many seconds ago the files were read. */
const AGAIN_MS = 1_000

type Open =
  | { dialog: 'source'; kind: FileKind }
  | { dialog: 'change' }
  | { dialog: 'name'; master?: MasterView }
  | { dialog: 'read'; reads: TestRead[] }
  | { dialog: 'compare'; file: string }
  | AccountOpen

const isOfAccount = (open: Open): open is AccountOpen => open.dialog.startsWith('account')
const fileOf = (again: WrittenAgain): string => `${again.kind} ${again.segment} ${again.day}`

function NoMaster({ maySet, onAdd }: { maySet: boolean; onAdd: () => void }) {
  const canSave = useCanSave()
  return (
    <Panel aria-label="No master yet" className="flex flex-col items-center gap-2.5 px-5 py-12 text-center">
      <FolderIcon aria-hidden="true" className="size-[34px] text-muted-foreground" />
      <h2 className="text-base font-semibold">No master yet</h2>
      <p className="max-w-[460px] text-muted-foreground">
        A master is the account whose trades are mirrored. You can add several, each with its own clients. The app reads the trades, shows the positions, and sends nothing.
      </p>
      {maySet ? (
        <AppButton kind="primary" className="mt-1.5" disabled={!canSave} onClick={onAdd}>
          <PlusIcon />
          Add a master
        </AppButton>
      ) : (
        <p className="pt-1.5 text-muted-foreground">A person with the right “Everything” sets it up.</p>
      )}
    </Panel>
  )
}

/** A master that was only named. */
function NoFiles({ maySet, onSetUp, onAccount }: { maySet: boolean; onSetUp: (kind: FileKind) => void; onAccount: () => void }) {
  const canSave = useCanSave()
  return (
    <Panel aria-label="No trade files yet" className="flex flex-col items-center gap-2.5 px-5 py-10 text-center">
      <h2 className="text-base font-semibold">No trade files yet</h2>
      <p className="max-w-[520px] text-muted-foreground">
        Choose where this master’s trades come from: the trade files of the dealer software, one kind or both, or one XTS account read through its log in. When the
        account’s trades are in the files, the files are the better source.
      </p>
      {maySet ? (
        <div className="flex flex-wrap justify-center gap-2 pt-1.5">
          {KINDS.map((kind, place) => (
            <AppButton key={kind} kind={place === 0 ? 'primary' : 'outline'} disabled={!canSave} onClick={() => onSetUp(kind)}>
              <FolderIcon />
              Set up {kindWords(kind)} files
            </AppButton>
          ))}
          <AppButton disabled={!canSave} onClick={onAccount}>
            <UserIcon />
            Set up an XTS account
          </AppButton>
        </div>
      ) : (
        <p className="pt-1.5 text-muted-foreground">A person with the right “Everything” sets it up.</p>
      )}
    </Panel>
  )
}

/** The other kind of file, while only one is set up. */
function SetUpOther({ kind, onSetUp }: { kind: FileKind; onSetUp: () => void }) {
  const canSave = useCanSave()
  return (
    <Panel aria-label={`${kindWords(kind)} files`} className="flex flex-col items-center justify-center gap-2 px-5 py-6 text-center">
      <h2 className="text-sm font-medium">{kindWords(kind)} files</h2>
      <p className="text-muted-foreground">Not set up. A trade that stands in both kinds of file counts once.</p>
      <AppButton size="small" disabled={!canSave} onClick={onSetUp}>
        <FolderIcon />
        Set up {kindWords(kind)} files
      </AppButton>
    </Panel>
  )
}

function NoticeBanner({ notice, may, onOpen, onLines }: { notice: Notice; may: boolean; onOpen: (open: Open) => void; onLines?: () => void }) {
  const canSave = useCanSave()
  const chosen = useChosenMaster()
  const { tone, title, text } = noticeWords(notice)
  const tryNow = (kind: FileKind) => void engine.tryMasterNow(chosen, kind).catch((e: unknown) => toastFailure('The folder was not tried', e))
  const end = () => {
    if (notice.about === 'lines_not_read') {
      return onLines && (
        <AppButton size="small" onClick={onLines}>
          Show the lines
        </AppButton>
      )
    }
    if (!may) return null
    if (notice.about === 'folder_lost' || notice.about === 'cannot_open') {
      return (
        <AppButton size="small" onClick={() => tryNow(notice.kind)}>
          Try now
        </AppButton>
      )
    }
    if (notice.about === 'written_again') {
      return (
        <AppButton size="small" kind="primary" disabled={!canSave} onClick={() => onOpen({ dialog: 'compare', file: fileOf(notice) })}>
          Compare
        </AppButton>
      )
    }
    return null
  }
  return (
    <Banner tone={tone} title={title} end={end()}>
      {text}
    </Banner>
  )
}

const noticeKey = (notice: Notice): string => {
  switch (notice.about) {
    case 'written_again':
      return `again ${fileOf(notice)}`
    case 'cannot_open':
      return `open ${notice.kind} ${notice.segment}`
    case 'folder_lost':
    case 'no_file':
      return `${notice.about} ${notice.kind}`
    default:
      return notice.about
  }
}

function Sources({ master, maySet, may, onOpen }: { master: MasterView; maySet: boolean; may: boolean; onOpen: (open: Open) => void }) {
  const canSave = useCanSave()
  const [tab, setTab] = useState<RecordsTab>('positions')
  const onLines = tab === 'lines' ? undefined : () => setTab('lines')
  return (
    <>
      {master.notices.map((notice) => (
        <NoticeBanner key={noticeKey(notice)} notice={notice} may={may} onOpen={onOpen} onLines={onLines} />
      ))}
      {master.account ? (
        <>
          <AccountNotices account={master.account} may={may} onOpen={onOpen} onLines={onLines} />
          <AccountCard account={master.account} maySet={maySet} may={may} onChange={() => onOpen({ dialog: 'account' })} />
        </>
      ) : (
        <div className="grid grid-cols-[repeat(auto-fit,minmax(420px,1fr))] gap-3">
          {KINDS.map((kind) => {
            const source = sourceOf(master, kind)
            const change = () => onOpen({ dialog: 'source', kind })
            if (source) return <SourceCard key={kind} source={source} maySet={maySet} canSave={canSave} onChange={change} />
            return maySet && <SetUpOther key={kind} kind={kind} onSetUp={change} />
          })}
        </div>
      )}
      <MasterRecords master={master} may={may} tab={tab} onTab={setTab} />
    </>
  )
}

export function MasterPage() {
  const me = useMe()
  const canSave = useCanSave()
  const [open, setOpen] = useState<Open | null>(null)
  const [isReading, setIsReading] = useState(false)
  const [pressed, setPressed] = useState<number | null>(null)
  const { data, error, isPending, refetch } = useQuery({ ...mastersQuery, refetchInterval: AGAIN_MS })
  const clients = useQuery(accountsQuery).data?.clients ?? []
  const [maySet, may] = [me.may.includes('change_settings'), me.may.includes('daily_work')]
  const master = data?.masters.find((m) => m.id === pressed) ?? data?.masters[0]
  const hasFiles = !!master && master.sources.length > 0
  const isSetUp = hasFiles || !!master?.account
  const close = () => setOpen(null)
  const testRead = async (id: number) => {
    setIsReading(true)
    try {
      setOpen({ dialog: 'read', reads: await engine.testReadMaster(id) })
    } catch (e) {
      toastFailure('The test read was not done', e)
    } finally {
      setIsReading(false)
    }
  }
  const again = master?.notices.find((n) => n.about === 'written_again' && open?.dialog === 'compare' && fileOf(n) === open.file)
  return (
    <>
      <PageHead title="Master source" about="The masters’ own trades, from the trade files of the dealer software or from an XTS account. The app only reads them.">
        {master?.account && may && <AccountButtons master={master.id} onOpen={setOpen} />}
        {hasFiles && may && (
          <AppButton busy={isReading} disabled={!canSave} onClick={() => void testRead(master.id)}>
            <FileTextIcon />
            Test read
          </AppButton>
        )}
        {hasFiles && maySet && (
          <AppButton disabled={!canSave} onClick={() => setOpen({ dialog: 'change' })}>
            <ArrowLeftRightIcon />
            Change master
          </AppButton>
        )}
        {master && maySet && (
          <>
            <AppButton disabled={!canSave} onClick={() => setOpen({ dialog: 'name', master })}>
              <PencilIcon />
              Name or delete
            </AppButton>
            <AppButton kind="primary" disabled={!canSave} onClick={() => setOpen({ dialog: 'name' })}>
              <PlusIcon />
              Add a master
            </AppButton>
          </>
        )}
      </PageHead>
      {canSave && !data && <Refusal error={error} title="The masters could not be read" onRetry={() => void refetch()} />}
      {isPending && <Loading />}
      {data && !master && <NoMaster maySet={maySet} onAdd={() => setOpen({ dialog: 'name' })} />}
      {data && master && (
        // Its tables and dialogs start anew for another master.
        <ChosenMaster key={master.id} value={master.id}>
          <MasterList masters={data.masters} clientsOf={(id) => clients.filter((c) => c.draft.master_id === id).length} chosen={master.id} onChoose={setPressed} />
          {isSetUp ? (
            <Sources master={master} maySet={maySet} may={may} onOpen={setOpen} />
          ) : (
            <NoFiles maySet={maySet} onSetUp={(kind) => setOpen({ dialog: 'source', kind })} onAccount={() => setOpen({ dialog: 'account' })} />
          )}
          {open?.dialog === 'source' && <SourceDialog kind={open.kind} source={sourceOf(master, open.kind)} onClose={close} />}
          {open?.dialog === 'change' && <ChangeMasterDialog master={master} onClose={close} />}
          {again?.about === 'written_again' && <CompareDialog again={again} onClose={close} />}
          {open && isOfAccount(open) && <AccountDialogs master={master} open={open} onClose={close} />}
        </ChosenMaster>
      )}
      {open?.dialog === 'read' && <TestReadDialog reads={open.reads} back="Close" onBack={close} />}
      {open?.dialog === 'name' && <NameDialog master={open.master} onSaved={setPressed} onClose={close} />}
    </>
  )
}
