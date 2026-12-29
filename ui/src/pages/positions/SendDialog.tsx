// The question before orders of Correct and Close. It opens with positions that were just read again, and the engine
// reads once more before it sends: when a client has something else by then, nothing goes out and the new order is shown.
import { useEffect, useState } from 'react'
import { AppButton } from '@/components/app/button'
import { AppDialog } from '@/components/app/dialog'
import { TextField } from '@/components/app/fields'
import { Refusal } from '@/components/app/note'
import { Loading } from '@/components/app/page'
import { useSubmit } from '@/hooks/use-submit'
import { correctionCalls, PRICES_AGAIN_MS, type Ask, type Line, type Preview, type Sent } from '@/lib/engine/corrections'
import { useCanSave } from '@/lib/engine/live'
import { fmtClock, signed } from '@/lib/format'
import { ManyLines, OneClientEach } from './ManyLines'
import { ContractName, Facts, Quiet, SendButton, SideTag } from './parts'
import { SentDialog } from './SentDialog'
import { limitName, lineKey, lotsWords, ordersOf, rupee, sendWords, SIDE, standingWords, whyWords, withPricesOf } from './words'

const CLOSE_WORD = 'CLOSE'

const askTitle = (ask: Ask, { mode, lines }: Preview): string => {
  const kind = mode === 'live' ? 'real' : 'pretend'
  if (lines.length === 1 && !lines[0]!.order && !lines[0]!.refused) return 'Set the count right?'
  if (lines.length === 1) return ask.what === 'close' ? `Close this position with a ${kind} order?` : `Send this ${kind} order?`
  if (ask.what === 'correct') return `Correct ${lines.length} differences with ${kind} orders?`
  if (ask.key === null && ask.client_id === null) return 'Close everything the app opened, for every client?'
  if (ask.key === null) return `Close everything the app opened for ${lines[0]?.client}?`
  return `Close it for ${lines.length} clients?`
}

const factsOf = (line: Line, before: Line | undefined): [string, React.ReactNode][] => {
  const { order } = line
  return [
    ['Client', `${line.client} (${line.account}), ${line.size}`],
    ...(before ? [['Has now', `${signed(line.from)}, before it was ${signed(before.from)}`] as [string, React.ReactNode]] : []),
    ...(before?.order
      ? [['Order before', <s key="b" className="font-normal text-muted-foreground">{`${SIDE[before.order.side]} ${before.order.units.toLocaleString('en-IN')}`}</s>] as [string, React.ReactNode]]
      : []),
    ...(order
      ? ([
          [
            before ? 'New order' : 'Order',
            <span key="o">
              <SideTag side={order.side} /> {order.units.toLocaleString('en-IN')} {line.contract} <Quiet>({lotsWords(order, line.product)})</Quiet>
            </span>,
          ],
          [
            limitName(order),
            <span key="l">
              {rupee(order.limit)} <Quiet>(last price {rupee(order.last_price)})</Quiet>
            </span>,
          ],
        ] as [string, React.ReactNode][])
      : ([['Contract', <ContractName key="c" contract={line.contract} product={line.product} />]] as [string, React.ReactNode][])),
    [
      'Position after',
      line.to === 0 && line.master !== 0
        ? `${signed(line.from)} → 0. The master keeps ${signed(line.master)}`
        : `${signed(line.from)} → ${signed(line.to)}, ${whyWords(line)}`,
    ],
  ]
}

const AFTER = {
  correct: 'From then on this contract is mirrored to the client again.',
  close: 'It stays closed until the master has no position in this contract. “Correct” brings it back earlier.',
  own: 'The client opened it, not the app. Nothing else changes.',
  count: 'The client has the right position at the broker. The app only counts it from now on, and no order is sent.',
}

const smallPrint = (ask: Ask, line: Line): string => {
  if (line.standing.is === 'clients_own') return AFTER.own
  return ask.what === 'correct' && !line.order ? AFTER.count : AFTER[ask.what]
}

export function SendDialog({ ask, onForget, onClose }: { ask: Ask; onForget?: () => void; onClose: () => void }) {
  const canSave = useCanSave()
  const [preview, setPreview] = useState<Preview | null>(null)
  /** What was confirmed when the engine said that it has changed. */
  const [before, setBefore] = useState<Line | null>(null)
  const [left, setLeft] = useState<ReadonlySet<string>>(new Set())
  const [word, setWord] = useState('')
  const [sent, setSent] = useState<{ lines: Line[]; answers: Sent[] } | null>(null)
  const reading = useSubmit()
  const sending = useSubmit()
  const [notSent, setNotSent] = useState<string | null>(null)

  const read = () =>
    reading.run(async () => {
      setPreview(null)
      setPreview(await correctionCalls.preview(ask))
    })
  // Once, when the question opens: positions that change behind it must not change what a person reads.
  // oxlint-disable-next-line react-hooks/exhaustive-deps
  useEffect(() => void read(), [])
  // The prices follow the market: the limit of an order is worked out from the last price at the moment it goes out.
  const isAsking = preview !== null && sent === null && !sending.busy
  useEffect(() => {
    if (!isAsking) return
    const again = async () => {
      const now = await correctionCalls.preview(ask).catch(() => null)
      if (now) setPreview((shown) => (shown && shown.mode === now.mode ? { ...now, lines: withPricesOf(shown.lines, now.lines) } : shown))
    }
    const timer = setInterval(() => void again(), PRICES_AGAIN_MS)
    return () => clearInterval(timer)
  }, [ask, isAsking])

  const lines = preview?.lines ?? []
  const only = lines.length === 1 ? lines[0]! : null
  const chosen = lines.filter((l) => !l.refused && !left.has(lineKey(l)))
  const isEverything = ask.what === 'close' && ask.key === null && ask.client_id === null
  const isLive = preview?.mode === 'live'
  const maySend = canSave && chosen.length > 0 && (!isEverything || word.trim().toUpperCase() === CLOSE_WORD)

  const send = () =>
    sending.run(async () => {
      if (!preview) return
      setNotSent(null)
      const answers = await correctionCalls.send(ask.what, preview.mode, chosen.map(({ client_id, key, from, to }) => ({ client_id, key, from, to })))
      if (!only) return setSent({ lines, answers })
      const [answer] = answers
      if (answer?.outcome === 'changed') {
        setBefore(only)
        return void (await read())
      }
      if (answer?.outcome === 'not_sent') return setNotSent(answer.words ?? 'Nothing was sent.')
      onClose()
    })

  const again = () => {
    setSent(null)
    setLeft(new Set())
    setWord('')
    void read()
  }
  if (sent) return <SentDialog ask={ask} lines={sent.lines} answers={sent.answers} onAgain={again} onClose={onClose} />
  return (
    <AppDialog
      title={before ? 'Nothing was sent: the quantity has changed' : preview ? (lines.length === 0 ? 'There is nothing to do' : askTitle(ask, preview)) : 'Reading the positions again'}
      about={
        before
          ? 'Between your look and the order, the position of the client has changed. Please confirm the new order.'
          : preview
            ? `The positions were read again at ${fmtClock(preview.read_at)}.${only?.standing && ask.what === 'correct' && !only.refused ? ` ${only.client}: ${standingWords(only.standing).words.toLowerCase()}.` : ''}${lines.length > 1 && !isEverything ? ' Take the tick away where nothing should be sent.' : ''}`
            : 'One moment. Nothing is sent before you confirm it.'
      }
      width={only || !preview ? 520 : isEverything ? 520 : 780}
      busy={sending.busy}
      onClose={onClose}
      onSubmit={() => maySend && void send()}
      buttons={
        <>
          {only && onForget && (
            <AppButton className="mr-auto" disabled={!canSave || sending.busy} onClick={onForget}>
              I closed this myself
            </AppButton>
          )}
          <AppButton kind="quiet" disabled={sending.busy} onClick={onClose}>
            {chosen.length > 0 || !preview ? 'Cancel' : 'Close'}
          </AppButton>
          {chosen.length > 0 && (
            <SendButton isLive={isLive} busy={sending.busy} disabled={!maySend}>
              {before ? 'Send the new order' : sendWords(ordersOf(chosen), preview!.mode)}
            </SendButton>
          )}
        </>
      }
    >
      {reading.busy && <Loading rows={3} />}
      <Refusal error={reading.refusal} title="The positions could not be read again" onRetry={() => void read()} />
      {only && (
        <>
          <Facts facts={factsOf(only, before ?? undefined)} />
          {only.refused ? <Refusal error={only.refused} title="Nothing can be sent now" /> : <p className="text-2xs text-muted-foreground">{smallPrint(ask, only)}</p>}
        </>
      )}
      {lines.length > 1 && !isEverything && (
        <ManyLines what={ask.what} lines={lines} left={left} onLeft={setLeft} />
      )}
      {lines.length > 1 && isEverything && <OneClientEach lines={lines} />}
      {isEverything && lines.length > 0 && (
        <TextField label={`Type ${CLOSE_WORD} to go on`} value={word} onChange={setWord} autoFocus />
      )}
      {notSent && <Refusal error={notSent} title="Nothing was sent" />}
      <Refusal error={sending.refusal} title="Nothing was sent" />
    </AppDialog>
  )
}
