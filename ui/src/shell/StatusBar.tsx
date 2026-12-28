// The bar at the bottom: the last thing that happened, the date and the clock in IST.
import { useQuery } from '@tanstack/react-query'
import { CircleXIcon, InfoIcon } from 'lucide-react'
import { useNow } from '@/hooks/use-now'
import { useToday } from '@/hooks/use-today'
import { useDatabase, useDatabaseBack } from '@/lib/engine/live'
import { dashboardQuery } from '@/lib/engine/queries'
import { actionSentence } from '@/lib/engine/words'
import { fmtClock, fmtDate, toMs } from '@/lib/format'

function Latest() {
  const latest = useQuery(dashboardQuery(useToday())).data?.latest[0]
  const back = useDatabaseBack()
  const news = back && (!latest || toMs(back) > toMs(latest.at)) ? { at: back, words: 'Database is up again' } : null
  const shown = news ?? (latest && { at: latest.at, words: actionSentence(latest) })
  return (
    <>
      <span className="text-muted-foreground">Latest</span>
      <span aria-live="polite" className="truncate">
        {shown ? `${fmtClock(shown.at)} · ${shown.words}` : 'Nothing yet today'}
      </span>
    </>
  )
}

export function StatusBar({ onAbout }: { onAbout: () => void }) {
  const now = useNow(1000)
  const database = useDatabase()
  return (
    <footer className="flex min-h-7 items-center gap-x-2.5 pr-2.5 pl-1 text-2xs">
      {database?.state === 'down' ? (
        <span role="alert" className="inline-flex items-center gap-1.5 text-destructive">
          <CircleXIcon aria-hidden="true" className="size-3.5" />
          Database stopped since {fmtClock(database.since)}
        </span>
      ) : (
        <Latest />
      )}
      <span className="ml-auto whitespace-nowrap">{fmtDate(now)}</span>
      <span className="font-mono whitespace-nowrap">{fmtClock(now)}</span>
      <button type="button" aria-label="About this version" title="About this version" className="rounded-sm p-0.5 hover:bg-accent" onClick={onAbout}>
        <InfoIcon aria-hidden="true" className="size-3.5" />
      </button>
    </footer>
  )
}
