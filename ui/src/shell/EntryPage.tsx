// The frame of every page before the log in: what the app does at the left, the form at the right.
import type { ReactNode, SubmitEvent } from 'react'
import { ModeBadge } from '@/components/app/badges'
import { BrandMark } from '@/components/app/brand'
import { Note } from '@/components/app/note'
import { RUN } from '@/components/run/words'
import { brand } from '@/lib/brand'
import { useAppState, useDatabase } from '@/lib/engine/live'
import type { AppState } from '@/lib/engine/types'
import { fmtClock } from '@/lib/format'

/** Four made-up clients, to show what mirroring is. */
const CLIENTS = [
  { name: 'Client 1', size: '1x', y: 60, line: 1 },
  { name: 'Client 2', size: '1.5x', y: 140, line: 0.85 },
  { name: 'Client 3', size: '2 lots', y: 220, line: 0.7 },
  { name: 'Client 4', size: '0.5x', y: 300, line: 0.55 },
]

function Picture() {
  return (
    <svg role="img" aria-label="One master trade goes to every client account" viewBox="0 0 580 360" className="h-auto w-full max-w-[580px]">
      {CLIENTS.map((c) => (
        <g key={c.name}>
          <path d={`M250 180 C 330 180 330 ${c.y} 410 ${c.y}`} className="fill-none stroke-primary stroke-[2.5]" strokeOpacity={c.line} />
          <rect x="410" y={c.y - 19} width="150" height="38" rx="8" className="fill-card stroke-border" />
          <text x="424" y={c.y + 4.5} className="fill-foreground text-[13px]">
            {c.name}
          </text>
          <text x="546" y={c.y + 4.5} textAnchor="end" className="fill-muted-foreground font-mono text-[12px]">
            {c.size}
          </text>
        </g>
      ))}
      <rect x="20" y="146" width="230" height="68" rx="10" className="fill-card stroke-primary stroke-[1.5]" />
      <text x="38" y="175" className="fill-foreground text-[15px] font-medium">
        Master
      </text>
      <text x="38" y="197" className="fill-muted-foreground text-[13px]">
        One executed trade
      </text>
    </svg>
  )
}

/** Which PC this is, once it is known: a new one can still become either. */
function pcWords(app: AppState): string {
  if (app.state === 'no_main_pc') return ` · ${app.pc}, office PC`
  if (app.state !== 'ready' || app.first_admin_needed) return ''
  return app.office ? ` · ${app.office.pc}, office PC of ${app.office.main_pc}` : ' · Main PC'
}

export function EntryPage({
  title,
  about,
  onSubmit,
  children,
}: {
  title: string
  about: ReactNode
  onSubmit: () => void
  children: ReactNode
}) {
  const app = useAppState()
  const database = useDatabase()
  const submit = (e: SubmitEvent<HTMLFormElement>) => {
    e.preventDefault()
    onSubmit()
  }
  return (
    <div className="flex h-full flex-wrap overflow-y-auto bg-card">
      <section className="flex min-w-0 flex-[3_1_480px] flex-col gap-7 bg-sidebar px-12 py-10">
        <div className="flex items-center gap-3">
          <BrandMark className="size-10" />
          <strong className="text-xl font-semibold">{brand.product}</strong>
        </div>
        <div className="my-auto flex flex-col gap-[26px]">
          <Picture />
          <p className="max-w-[480px] text-[1.375rem] leading-[30px] font-medium">
            Every executed trade of the master, mirrored to each client.
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-3">
          {app?.state === 'ready' && (
            <>
              <ModeBadge mode={app.mode} />
              <span>Mirroring is {RUN[app.run].words.toLowerCase()}</span>
            </>
          )}
        </div>
      </section>
      <main className="flex min-w-0 flex-[2_1_340px] flex-col px-12 py-10">
        <form onSubmit={submit} noValidate className="m-auto flex w-full max-w-[360px] flex-col gap-[18px] py-4">
          <div>
            <h1 className="text-2xl leading-[30px] font-medium">{title}</h1>
            <p className="mt-1 text-muted-foreground">{about}</p>
          </div>
          {database?.state === 'down' && (
            <Note tone="bad" title={`The database stopped at ${fmtClock(database.since)}`}>
              {brand.product} starts it again by itself. Until then nobody can log in.
            </Note>
          )}
          {children}
        </form>
        <p className="mx-auto w-full max-w-[360px] text-2xs text-muted-foreground">
          Version {app?.version.version}
          {app && pcWords(app)}
        </p>
      </main>
    </div>
  )
}
