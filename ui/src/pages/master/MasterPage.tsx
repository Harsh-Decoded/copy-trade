// The Master source page: which trade files are the master, whether they are read, and what they say.
import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { ArrowLeftRightIcon, FileTextIcon, FolderIcon } from 'lucide-react'
import { AppButton } from '@/components/app/button'
import { Banner, Refusal } from '@/components/app/note'
import { Loading, PageHead, Panel } from '@/components/app/page'
import { engine } from '@/lib/engine/api'
import { useCanSave, useMe } from '@/lib/engine/live'
import { masterQuery } from '@/lib/engine/queries'
import type { FileKind, MasterView, Notice, TestRead, WrittenAgain } from '@/lib/engine/types'
import { toastFailure } from '@/lib/toast'
import { ChangeMasterDialog } from './ChangeMasterDialog'
import { CompareDialog } from './CompareDialog'
import { MasterRecords, type RecordsTab } from './MasterRecords'
import { SourceCard } from './SourceCard'
import { SourceDialog } from './SourceDialog'
import { TestReadDialog } from './TestReadDialog'
import { KINDS, kindWords, noticeWords, sourceOf } from './words'

/** The page says how many seconds ago the files were read. */
const AGAIN_MS = 1_000

type Open =
  | { dialog: 'source'; kind: FileKind }
  | { dialog: 'change' }
  | { dialog: 'read'; reads: TestRead[] }
  | { dialog: 'compare'; file: string }

const fileOf = (again: WrittenAgain): string => `${again.kind} ${again.segment} ${again.day}`

function NoMaster({ maySet, onSetUp }: { maySet: boolean; onSetUp: (kind: FileKind) => void }) {
  const canSave = useCanSave()
  return (
    <Panel aria-label="No master yet" className="flex flex-col items-center gap-2.5 px-5 py-12 text-center">
      <FolderIcon aria-hidden="true" className="size-[34px] text-muted-foreground" />
      <h2 className="text-base font-semibold">No master yet</h2>
      <p className="max-w-[460px] text-muted-foreground">
        Choose where the master’s trades come from. You can use one kind of file or both. The app reads them, shows the positions, and sends nothing.
      </p>
      {maySet ? (
        <div className="flex flex-wrap gap-2 pt-1.5">
          {KINDS.map((kind, place) => (
            <AppButton key={kind} kind={place === 0 ? 'primary' : 'outline'} disabled={!canSave} onClick={() => onSetUp(kind)}>
              <FolderIcon />
              Set up {kindWords(kind)} files
            </AppButton>
          ))}
        </div>
      ) : (
        <p className="pt-1.5 text-muted-foreground">A person with the right “Everything” sets it up.</p>
      )}
      <p className="mt-1.5 text-2xs text-muted-foreground">An XTS account as the master comes in part 8.</p>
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
  const { tone, title, text } = noticeWords(notice)
  const tryNow = (kind: FileKind) => void engine.tryMasterNow(kind).catch((e: unknown) => toastFailure('The folder was not tried', e))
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
  return (
    <>
      {master.notices.map((notice) => (
        <NoticeBanner key={noticeKey(notice)} notice={notice} may={may} onOpen={onOpen} onLines={tab === 'lines' ? undefined : () => setTab('lines')} />
      ))}
      <div className="grid grid-cols-[repeat(auto-fit,minmax(420px,1fr))] gap-3">
        {KINDS.map((kind) => {
          const source = sourceOf(master, kind)
          const change = () => onOpen({ dialog: 'source', kind })
          if (source) return <SourceCard key={kind} source={source} maySet={maySet} canSave={canSave} onChange={change} />
          return maySet && <SetUpOther key={kind} kind={kind} onSetUp={change} />
        })}
      </div>
      <MasterRecords master={master} may={may} tab={tab} onTab={setTab} />
    </>
  )
}

export function MasterPage() {
  const me = useMe()
  const canSave = useCanSave()
  const [open, setOpen] = useState<Open | null>(null)
  const [isReading, setIsReading] = useState(false)
  const { data: master, error, isPending, refetch } = useQuery({ ...masterQuery, refetchInterval: AGAIN_MS })
  const [maySet, may] = [me.may.includes('change_settings'), me.may.includes('daily_work')]
  const close = () => setOpen(null)
  const isSetUp = !!master && master.sources.length > 0
  const testRead = async () => {
    setIsReading(true)
    try {
      setOpen({ dialog: 'read', reads: await engine.testReadMaster() })
    } catch (e) {
      toastFailure('The test read was not done', e)
    } finally {
      setIsReading(false)
    }
  }
  const again = master?.notices.find((n) => n.about === 'written_again' && open?.dialog === 'compare' && fileOf(n) === open.file)
  return (
    <>
      <PageHead title="Master source" about="The master’s own trades, read from the trade files of the dealer software. Files are only read, never changed.">
        {isSetUp && may && (
          <AppButton busy={isReading} disabled={!canSave} onClick={() => void testRead()}>
            <FileTextIcon />
            Test read
          </AppButton>
        )}
        {isSetUp && maySet && (
          <AppButton disabled={!canSave} onClick={() => setOpen({ dialog: 'change' })}>
            <ArrowLeftRightIcon />
            Change master
          </AppButton>
        )}
      </PageHead>
      {canSave && !master && <Refusal error={error} title="The master could not be read" onRetry={() => void refetch()} />}
      {isPending && <Loading />}
      {master && !isSetUp && <NoMaster maySet={maySet} onSetUp={(kind) => setOpen({ dialog: 'source', kind })} />}
      {master && isSetUp && <Sources master={master} maySet={maySet} may={may} onOpen={setOpen} />}
      {master && open?.dialog === 'source' && <SourceDialog kind={open.kind} source={sourceOf(master, open.kind)} onClose={close} />}
      {master && open?.dialog === 'change' && <ChangeMasterDialog master={master} onClose={close} />}
      {open?.dialog === 'read' && <TestReadDialog reads={open.reads} back="Close" onBack={close} />}
      {again?.about === 'written_again' && <CompareDialog again={again} onClose={close} />}
    </>
  )
}
