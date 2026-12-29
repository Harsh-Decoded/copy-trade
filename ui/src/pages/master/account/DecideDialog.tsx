// The app and the broker disagree about positions of the master: a person looks at the dealer software and decides for
// each contract.
import { useState } from 'react'
import { AppButton } from '@/components/app/button'
import { AppDialog } from '@/components/app/dialog'
import { Banner, Refusal } from '@/components/app/note'
import { Num, Signed } from '@/components/app/numbers'
import { Panel } from '@/components/app/page'
import { DataTable, type Column } from '@/components/app/table'
import { useSubmit } from '@/hooks/use-submit'
import { useToday } from '@/hooks/use-today'
import { accountSource, type AccountSource, type PositionAnswer, type PositionQuestion } from '@/lib/engine/account-source'
import { useCanSave } from '@/lib/engine/live'
import { fmtWhen } from '@/lib/format'
import { useChosenMaster } from '../chosen'
import { answersOf, missedWords, questionKey, tradeWords } from './words'

const CONTRACT: Column<PositionQuestion>[] = [
  { id: 'contract', head: 'Contract', cell: (q) => <strong className="font-medium">{q.contract}</strong> },
  { id: 'product', head: 'Held as', cell: (q) => q.product.toUpperCase() },
]
const EARLIER: Column<PositionQuestion>[] = [
  ...CONTRACT,
  { id: 'app', head: 'The app counted', right: true, cell: (q) => <Signed n={q.app} /> },
  {
    id: 'broker',
    head: 'At the broker',
    right: true,
    cell: (q) => (q.broker === null ? <span className="text-muted-foreground">Not listed</span> : <Signed n={q.broker} />),
  },
]
const MISSING: Column<PositionQuestion>[] = [...CONTRACT, { id: 'trade', head: 'Missing trade', cell: (q) => <Num className="whitespace-normal">{tradeWords(q)}</Num> }]

/** `account` is always the newest one: the engine refuses an answer to a question that is not open any more. */
export function DecideDialog({ account, about, onClose }: { account: AccountSource; about: 'different' | 'missing'; onClose: () => void }) {
  const master = useChosenMaster()
  const today = useToday()
  const canSave = useCanSave()
  const [chosen, setChosen] = useState<Record<string, PositionAnswer>>({})
  const { busy, refusal, run } = useSubmit()
  const isMissing = about === 'missing'
  const questions = account.questions.filter((asked) => (asked.about === 'missing') === isMissing)
  // The usual answer is filled in only for what stood here when the person began to read.
  const [read] = useState(() => new Set(questions.map(questionKey)))
  const answerOf = (asked: PositionQuestion): PositionAnswer | undefined => {
    const key = questionKey(asked)
    return chosen[key] ?? (read.has(key) ? answersOf(asked)[0]!.value : undefined)
  }
  const answers = questions.flatMap((asked) => {
    const answer = answerOf(asked)
    return answer ? [{ id: asked.id, answer }] : []
  })
  const isAnswered = answers.length === questions.length
  const missed = account.notices.find((notice) => notice.about === 'different')?.missed_since
  const decide = async () => {
    if (await run(() => accountSource.decide(master, answers))) onClose()
  }
  const use: Column<PositionQuestion> = {
    id: 'use',
    head: 'Use',
    width: '30%',
    cell: (asked) => (
      <select
        aria-label={`Use for ${asked.contract} ${asked.product.toUpperCase()}`}
        value={answerOf(asked) ?? ''}
        disabled={busy}
        onChange={(e) => setChosen({ ...chosen, [questionKey(asked)]: e.target.value as PositionAnswer })}
        className="h-7 w-full rounded-md border border-input bg-card px-1.5 text-xs text-foreground"
      >
        {answerOf(asked) === undefined && (
          <option value="" disabled>
            Choose
          </option>
        )}
        {answersOf(asked).map((answer) => (
          <option key={answer.value} value={answer.value}>
            {answer.words}
          </option>
        ))}
      </select>
    ),
  }
  return (
    <AppDialog
      title={isMissing ? (questions.length === 1 ? 'A trade is missing at the broker' : 'Trades are missing at the broker') : 'Positions of earlier days'}
      about={
        isMissing
          ? `XTS account ${account.account}. The broker’s list of today no longer has ${questions.length === 1 ? 'a trade' : 'trades'} that the app counted.`
          : `${account.account}, compared with the broker at ${fmtWhen(questions.at(-1)?.asked_at ?? account.compared_at, today)}.`
      }
      width={780}
      busy={busy}
      onClose={onClose}
      buttons={
        <>
          <AppButton kind="quiet" disabled={busy} onClick={onClose}>
            Decide later
          </AppButton>
          <AppButton kind="primary" busy={busy} disabled={!canSave || questions.length === 0 || !isAnswered} onClick={() => void decide()}>
            {questions.length === 1 ? 'Use this' : 'Use these'}
          </AppButton>
        </>
      }
    >
      <Refusal error={refusal} title="Nothing was decided" />
      {!isAnswered && (
        <Banner tone="warning" title="Something changed while this was open">
          Look at the numbers again and choose where nothing is chosen.
        </Banner>
      )}
      <Panel aria-label="Differences">
        <div className="max-h-80 overflow-y-auto">
          <DataTable label="Differences" columns={[...(isMissing ? MISSING : EARLIER), use]} rows={questions} rowKey={(asked) => asked.id} minWidth={680} />
        </div>
      </Panel>
      <ul className="flex list-disc flex-col gap-1 pl-[18px]">
        <li>Check the dealer software first.</li>
        {!isMissing && missed && <li>{missedWords(missed)}</li>}
        {isMissing ? (
          <li>“Taken back” takes the trade out of the master’s position. “Still counts” keeps it, and only newer trades are added.</li>
        ) : (
          questions.some((asked) => asked.broker === null) && <li>The broker’s list never names shares of earlier days.</li>
        )}
        <li>Nothing is bought or sold for your choice. When the number changes, the clients in this contract only get smaller until the master is flat.</li>
      </ul>
      <p className="text-2xs text-muted-foreground">Your choice is written to the record of actions.</p>
    </AppDialog>
  )
}
