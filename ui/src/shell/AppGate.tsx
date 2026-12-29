// Which page the window shows: the state of the app comes first, then who is logged in.
import { useEffect, useState, type ReactNode } from 'react'
import { useNavigate } from '@tanstack/react-router'
import { AskDialog } from '@/components/app/dialog'
import { brand } from '@/lib/brand'
import { engine } from '@/lib/engine/api'
import { useAppState, useQuitAsked } from '@/lib/engine/live'
import type { AppState } from '@/lib/engine/types'
import { FirstAdminPage } from './FirstAdminPage'
import { Frame } from './Frame'
import { LogInPage } from './LogInPage'
import { OwnPasswordPage } from './OwnPasswordPage'
import { ResetPage } from './ResetPage'
import { RestorePage } from './RestorePage'
import { BusyPage, StartCheckPage } from './StartPages'

/** An app without users: it starts from nothing or from a backup. */
function FirstPage() {
  const [isRestoring, setIsRestoring] = useState(false)
  return isRestoring ? <RestorePage onBack={() => setIsRestoring(false)} /> : <FirstAdminPage onRestore={() => setIsRestoring(true)} />
}

function pageFor(app: AppState | null, page: ReactNode): ReactNode {
  if (!app || app.state === 'starting') return <BusyPage words="Starting: checks and database" />
  if (app.state === 'stopping') return <BusyPage words="Stopping the database" />
  if (app.state === 'failed') return <StartCheckPage report={app.report} />
  if (app.reset_asked) return <ResetPage />
  if (app.first_admin_needed) return <FirstPage />
  if (!app.me) return <LogInPage ended={app.ended} />
  if (app.me.must_change) return <OwnPasswordPage me={app.me} />
  // A new person starts with a fresh frame: no open dialog or search of the last one.
  return <Frame key={app.me.user_id}>{page}</Frame>
}

function QuitDialog() {
  const [asked, close] = useQuitAsked()
  if (!asked) return null
  return (
    <AskDialog
      title={`Quit ${brand.product}?`}
      about={`The app and its database stop. Nothing is mirrored, exits included, until someone opens ${brand.product} again and presses Start.`}
      action="Quit"
      keep="Keep running"
      onAction={engine.quit}
      onClose={close}
    />
  )
}

export function AppGate({ children }: { children: ReactNode }) {
  const app = useAppState()
  const navigate = useNavigate()
  const loggedIn = app?.state === 'ready' && app.me !== null
  // Everyone starts on the Dashboard, not on the page the last person left open.
  useEffect(() => {
    if (!loggedIn) void navigate({ to: '/', replace: true, ignoreBlocker: true })
  }, [loggedIn, navigate])
  return (
    <>
      {pageFor(app, children)}
      {app?.state !== 'stopping' && <QuitDialog />}
    </>
  )
}
