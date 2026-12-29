// The connection of an office PC (part 10): why there is no main PC, and what a person can do about it. Also opened
// from the log in page, while the main PC is there.
import { useState, type ReactNode } from 'react'
import { FolderIcon } from 'lucide-react'
import { AppButton } from '@/components/app/button'
import { AskDialog } from '@/components/app/dialog'
import { Spinner } from '@/components/ui/spinner'
import { brand } from '@/lib/brand'
import { engine } from '@/lib/engine/api'
import { office, type NoMainPc } from '@/lib/engine/office'
import { toastFailure } from '@/lib/toast'
import { AddressForm } from './AddressForm'
import { ConnectPage } from './ConnectPage'
import { troubleOf } from './connection'
import { EntryPage } from './EntryPage'

type Pc = { pc: string; main_pc: string }

function ConnectionPage({ pc, title, needsCode, back, children }: { pc: Pc; title: string; needsCode?: boolean; back?: ReactNode; children: ReactNode }) {
  const [open, setOpen] = useState<'connect' | 'forget' | null>(null)
  if (open === 'connect') return <ConnectPage first={pc.main_pc} back="Back" onBack={() => setOpen(null)} />
  const openLogs = () => void engine.openLogFolder().catch((e: unknown) => toastFailure('The log folder did not open', e))
  return (
    <EntryPage title={title} about={`This PC is “${pc.pc}”, an office PC.`} onSubmit={() => {}}>
      {children}
      {/* A new address starts the form again with it. */}
      {!needsCode && <AddressForm key={pc.main_pc} mainPc={pc.main_pc} />}
      <div className="grid gap-2 border-t pt-4">
        <AppButton kind={needsCode ? 'primary' : 'outline'} onClick={() => setOpen('connect')}>
          Connect with a new code
        </AppButton>
        <AppButton onClick={openLogs}>
          <FolderIcon />
          Open log folder
        </AppButton>
        <AppButton kind="quiet" onClick={() => setOpen('forget')}>
          Use this PC without the main PC
        </AppButton>
        {back}
      </div>
      {open === 'forget' && (
        <AskDialog
          title="Use this PC without the main PC?"
          about={`This PC forgets the main PC, and ${brand.product} starts here as a new app: no users, no clients, no records. Nothing changes at the main PC. To come back, this PC needs a new code.`}
          action="Forget the main PC"
          keep="Stay an office PC"
          onAction={office.forget}
          onClose={() => setOpen(null)}
        />
      )}
    </EntryPage>
  )
}

export function NoMainPcPage({ app }: { app: NoMainPc }) {
  const { title, words, helps } = troubleOf(app.connection, app.main_pc)
  if (helps === 'wait') {
    return (
      <EntryPage title={title} about={`This PC is “${app.pc}”, an office PC.`} onSubmit={() => {}}>
        <p role="status" className="flex items-start gap-2">
          <Spinner className="mt-0.5" />
          <span className="min-w-0 wrap-anywhere">{words}</span>
        </p>
      </EntryPage>
    )
  }
  return (
    <ConnectionPage pc={app} title={title} needsCode={helps === 'code'}>
      <p role="status" className="wrap-anywhere">
        {words}
      </p>
      <p className="text-muted-foreground">The main PC mirrors by itself. It does not need this PC for it.</p>
    </ConnectionPage>
  )
}

/** From the log in page. */
export function ChangeConnectionPage({ pc, onBack }: { pc: Pc; onBack: () => void }) {
  return (
    <ConnectionPage
      pc={pc}
      title="Connection of this PC"
      back={
        <AppButton kind="quiet" onClick={onBack}>
          Back to the log in
        </AppButton>
      }
    >
      <p>The main PC answers at {pc.main_pc}. Change this only when the main PC has another address, or when this PC gets another job.</p>
    </ConnectionPage>
  )
}
