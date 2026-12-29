// Which page the window shows: the state of the app comes first, then who is logged in.
import { useEffect, useState, type ReactNode } from 'react'
import { useNavigate } from '@tanstack/react-router'
import { AskDialog } from '@/components/app/dialog'
import { brand } from '@/lib/brand'
import { engine } from '@/lib/engine/api'
import { useAppState, useQuitAsked } from '@/lib/engine/live'
import type { AppState } from '@/lib/engine/types'
import { ConnectionLost } from './ConnectionLost'
import { ConnectPage } from './ConnectPage'
import { FirstAdminPage } from './FirstAdminPage'
import { Frame } from './Frame'
import { LogInPage } from './LogInPage'
import { NoMainPcPage } from './NoMainPcPage'
import { OwnPasswordPage } from './OwnPasswordPage'
import { ResetPage } from './ResetPage'
import { RestorePage } from './RestorePage'
import { BusyPage, StartCheckPage } from './StartPages'

/** An app without users: it starts from nothing, from a backup, or as an office PC of another one. */
function FirstPage() {
  const [way, setWay] = useState<'new' | 'restore' | 'connect'>('new')
  if (way === 'restore') return <RestorePage onBack={() => setWay('new')} />
  if (way === 'connect') return <ConnectPage back="Back to the first page" onBack={() => setWay('new')} />
  return <FirstAdminPage onRestore={() => setWay('restore')} onConnect={() => setWay('connect')} />
}

function pageFor(app: AppState | null, page: ReactNode): ReactNode {
  if (!app || app.state === 'starting') return <BusyPage words="Starting" />
  if (app.state === 'stopping') return <BusyPage words="Closing" />
  if (app.state === 'failed') return <StartCheckPage report={app.report} isOffice={app.is_office_pc} />
  if (app.state === 'no_main_pc') return <NoMainPcPage app={app} />
  if (app.reset_asked) return <ResetPage />
  if (app.first_admin_needed) return <FirstPage />
  if (!app.me) return <LogInPage ended={app.ended} />
  if (app.me.must_change) return <OwnPasswordPage me={app.me} />
  // A new person starts with a fresh frame: no open dialog or search of the last one.
  return <Frame key={app.me.user_id}>{page}</Frame>
}

function QuitDialog({ isOffice, onClose }: { isOffice: boolean; onClose: () => void }) {
  return (
    <AskDialog
      title={`Quit ${brand.product}?`}
      about={
        isOffice
          ? 'It closes on this PC only, and you are logged out here. The main PC goes on: mirroring does not stop.'
          : `The app and its database stop. Nothing is mirrored, exits included, until someone opens ${brand.product} again and presses Start.`
      }
      action="Quit"
      keep="Keep running"
      onAction={engine.quit}
      onClose={onClose}
    />
  )
}

export function AppGate({ children }: { children: ReactNode }) {
  const app = useAppState()
  const navigate = useNavigate()
  const [quitAsked, closeQuit] = useQuitAsked()
  const loggedIn = app?.state === 'ready' && app.me !== null
  const office = app?.state === 'ready' ? app.office : null
  const isOffice = office !== null || app?.state === 'no_main_pc' || (app?.state === 'failed' && app.is_office_pc)
  // Everyone starts on the Dashboard, not on the page the last person left open.
  useEffect(() => {
    if (!loggedIn) void navigate({ to: '/', replace: true, ignoreBlocker: true })
  }, [loggedIn, navigate])
  return (
    <>
      {pageFor(app, children)}
      {/* The layer would lie over the question. */}
      {office?.lost_since && !quitAsked && <ConnectionLost pc={{ ...office, lost_since: office.lost_since }} />}
      {quitAsked && app?.state !== 'stopping' && <QuitDialog isOffice={isOffice} onClose={closeQuit} />}
    </>
  )
}
