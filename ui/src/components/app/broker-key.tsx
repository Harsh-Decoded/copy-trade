// The parts that the forms of an XTS key share: the server's address, the key and the secret, and what the test said. A
// log in is saved only with exactly what was tested.
import { useState } from 'react'
import { useSubmit, type Submit } from '@/hooks/use-submit'
import { StateBadge } from './badges'
import { PasswordField, TextField } from './fields'
import { Banner } from './note'

type Answer = { result: 'works'; id: string } | { result: 'refused' | 'no_answer'; words: string }

export type KeyTest<A extends Answer> = Submit & {
  /** What the broker said to what is filled in now; null after a change. */
  answer: A | null
  /** The id of the open test that fits the form. */
  id: string | null
  start: () => Promise<boolean>
  /** Logs the open test out, unless it was saved. */
  end: () => void
}

/** `of` is everything that the test depends on: another value makes the test worth nothing. */
export function useKeyTest<A extends Answer>(of: string, test: () => Promise<A>, cancel: (id: string) => Promise<void>): KeyTest<A> {
  const [done, setDone] = useState<{ of: string; answer: A } | null>(null)
  const submit = useSubmit()
  const answer = done?.of === of ? done.answer : null
  const end = () => {
    // A test that cannot be logged out now ends by itself after 10 minutes.
    if (done?.answer.result === 'works') void cancel(done.answer.id).catch(() => undefined)
  }
  return {
    ...submit,
    answer,
    id: answer?.result === 'works' ? answer.id : null,
    end,
    start: () =>
      submit.run(async () => {
        end()
        setDone(null)
        setDone({ of, answer: await test() })
      }),
  }
}

export const isPlain = (server: string): boolean => /^http:/i.test(server.trim())

export function PlainMark() {
  return <StateBadge tone="warning">Not encrypted</StateBadge>
}

export type KeyValues = { server: string; key: string; secret: string }

export function KeyFields({
  label,
  values,
  onChange,
  isSaved,
  fields,
}: {
  label: string
  values: KeyValues
  onChange: (values: KeyValues) => void
  /** A key is in the key store already: empty fields keep it. */
  isSaved: boolean
  fields: Record<string, string>
}) {
  const kept = isSaved ? 'Empty keeps the saved one' : undefined
  return (
    <>
      <TextField
        label={label}
        value={values.server}
        onChange={(server) => onChange({ ...values, server })}
        hint={isPlain(values.server) ? 'Not encrypted: keys and orders can be read on the way. Use https:// when the broker offers it' : 'As the broker gives it'}
        placeholder="https://"
        error={fields.server}
      />
      <div className="grid grid-cols-2 items-start gap-3">
        <PasswordField
          label="API key"
          value={values.key}
          onChange={(key) => onChange({ ...values, key })}
          hint="Kept in the Windows key store"
          placeholder={kept}
          error={fields.key}
        />
        <PasswordField
          label="Secret key"
          value={values.secret}
          onChange={(secret) => onChange({ ...values, secret })}
          hint="Never shown again, never in a log"
          placeholder={kept}
          error={fields.secret}
        />
      </div>
    </>
  )
}

export function KeyAnswer({ answer, works }: { answer: Answer | null; works: string }) {
  if (!answer) return null
  if (answer.result === 'works') {
    return (
      <Banner tone="ok" title="The log in works">
        {works}
      </Banner>
    )
  }
  return (
    <Banner tone="bad" title={answer.result === 'refused' ? 'The broker refused the log in' : 'The server gave no answer'}>
      {answer.words}
    </Banner>
  )
}

export function AboutTest({ children }: { children?: string }) {
  return (
    <p className="text-2xs text-muted-foreground">
      The test logs in for real, but sends no order. Another program that uses this key is logged out by it. {children}
    </p>
  )
}
