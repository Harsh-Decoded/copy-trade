// The window after the log in: the pages at the left, the header and the bar at the bottom around the open page.
import { useState, type ReactNode } from 'react'
import { KilledBanner } from '@/components/run/KillSwitch'
import { AboutDialog, OwnPasswordDialog } from './dialogs'
import { GuideStrip } from './GuideStrip'
import { Sidebar } from './Sidebar'
import { StatusBar } from './StatusBar'
import { TopBar } from './TopBar'

export type OpenDialog = 'about' | 'password' | null

export function Frame({ children }: { children: ReactNode }) {
  const [dialog, setDialog] = useState<OpenDialog>(null)
  const close = () => setDialog(null)
  return (
    <div className="flex h-full bg-sidebar">
      <Sidebar />
      <div className="flex min-w-0 flex-1 flex-col">
        <TopBar onOpen={setDialog} />
        <KilledBanner />
        <main className="mr-2 flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto rounded-xl bg-background px-[22px] py-[18px]">
          <GuideStrip />
          {children}
        </main>
        <StatusBar onAbout={() => setDialog('about')} />
      </div>
      {dialog === 'about' && <AboutDialog onClose={close} />}
      {dialog === 'password' && <OwnPasswordDialog onClose={close} />}
    </div>
  )
}
