// The whole path of one trade of a master: from where it was read to every order and fill of the clients.
import type { ReactNode } from 'react'
import { useQuery } from '@tanstack/react-query'
import { SidePanel } from '@/components/app/dialog'
import { Refusal } from '@/components/app/note'
import { Num } from '@/components/app/numbers'
import { Loading } from '@/components/app/page'
import { pathQuery, type ClientPath, type PathView } from '@/lib/engine/mirroring'
import type { Mark } from '@/lib/engine/types'
import { capital, fmtClock, fmtDate, fmtTime, fmtTimeMs, signed } from '@/lib/format'
import { MarkBadge } from './parts'
import { fillWords, orderWords, shouldWords, tradeSource } from './path'
import { didWords, seconds } from './words'

function Part({ title, mark, children }: { title: string; mark?: Mark; children: ReactNode }) {
  return (
    <section aria-label={title}>
      <div className="flex items-center justify-between gap-2 border-b pt-1.5 pb-0.5">
        <h3 className="text-xs font-semibold">{title}</h3>
        {mark && <MarkBadge mark={mark} />}
      </div>
      <ol className="divide-y">{children}</ol>
    </section>
  )
}

function Line({ at, words, more }: { at?: string; words: string; more?: string | null }) {
  return (
    <li className="grid grid-cols-[96px_minmax(0,1fr)] gap-2.5 py-1.5">
      <span className="text-muted-foreground">{at && <Num>{at}</Num>}</span>
      <div>
        <div>{words}</div>
        {more && <div className="text-2xs text-muted-foreground">{more}</div>}
      </div>
    </li>
  )
}

function Client({ path: { result, held, target, orders }, isTest }: { path: ClientPath; isTest: boolean }) {
  return (
    <Part title={`${result.client}, ${result.size}`} mark={result.mark}>
      <Line words={shouldWords(held, target)} more={result.words} />
      {orders.map((order) => (
        <Line key={order.id} at={fmtTimeMs(order.at)} words={orderWords(order, isTest)} more={fillWords(order)} />
      ))}
    </Part>
  )
}

function All({ path: { mode, step, read_at: readAt, trades, clients } }: { path: PathView }) {
  return (
    <>
      <Part title={`The master, ${step.master}`}>
        {trades.map((trade, i) => (
          <Line key={i} at={fmtTime(trade.at)} words={`${capital(didWords({ side: trade.is_buy ? 'buy' : 'sell', units: trade.units }))} at ${trade.price}`} more={tradeSource(trade)} />
        ))}
        <Line at={fmtTimeMs(readAt)} words={trades.some((trade) => trade.kind === null) ? 'Read from the broker' : 'Read from the file'} more={`${seconds(step.read_after_ms)} after the trade`} />
        <Line words={`The master now holds ${signed(step.after)}`} more={`Before: ${signed(step.before)}`} />
      </Part>
      {clients.map((client) => (
        <Client key={client.result.client_id} path={client} isTest={mode === 'test'} />
      ))}
      {clients.length === 0 && <p className="text-muted-foreground">No client followed this master at that time.</p>}
    </>
  )
}

export function PathPanel({ id, onClose }: { id: number; onClose: () => void }) {
  const { data: path, error, refetch } = useQuery(pathQuery(id))
  const step = path?.step
  return (
    <SidePanel
      title={step ? `${step.contract}, ${didWords(step)}` : 'The whole path'}
      about={step ? `${fmtDate(step.traded_at)}, ${fmtClock(step.traded_at)}. Number of this trade: ${id}` : `Number of this trade: ${id}`}
      onClose={onClose}
    >
      <Refusal error={error} title="It could not be read" onRetry={() => void refetch()} />
      {!path && !error && <Loading rows={6} />}
      {path && <All path={path} />}
    </SidePanel>
  )
}
