// The bar at the bottom: the last thing that happened, the date and the clock in IST.
import { useQuery } from '@tanstack/react-query'
import { CircleXIcon, InfoIcon } from 'lucide-react'
import { useNow } from '@/hooks/use-now'
import { useToday } from '@/hooks/use-today'
import { useDatabase, useDatabaseBack } from '@/lib/engine/live'
import { accountsQuery, dashboardQuery, marketDataQuery, mastersQuery } from '@/lib/engine/queries'
import { runQuery } from '@/lib/engine/mirroring'
import { actionSentence } from '@/lib/engine/words'
import { fmtClock, fmtDate, istDay, toMs } from '@/lib/format'

function Latest() {
  const today = useToday()
  const action = useQuery(dashboardQuery(today)).data?.latest[0]
  const engineNews = [
    useQuery(runQuery).data?.latest,
    useQuery(mastersQuery).data?.latest,
    useQuery(accountsQuery).data?.latest,
    useQuery(marketDataQuery).data?.latest,
  ]
  const back = useDatabaseBack()
  const news = [
    action && { at: action.at, words: actionSentence(action) },
    ...engineNews.filter((one) => one && istDay(one.at) === today),
    back && { at: back, words: 'Database is up again' },
  ].filter((one) => !!one)
  const shown = news.toSorted((a, b) => toMs(b.at) - toMs(a.at))[0]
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
