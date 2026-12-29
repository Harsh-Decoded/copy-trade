// Sends a form or a button press once, and keeps what the engine answered until the next try: the problems of the
// fields, or the refusal as a whole.
import { useState } from 'react'
import { EngineError } from '@/lib/engine/api'

export type Submit = {
  busy: boolean
  /** The refusal, unless every part of it is shown next to a field. */
  refusal: unknown
  fields: Record<string, string>
  /** True when it worked. A second press while the first one runs does nothing. */
  run: (send: () => Promise<unknown>) => Promise<boolean>
  clear: () => void
}

/** What the engine says about single fields. */
export const fieldsOf = (error: unknown): Record<string, string> => (error instanceof EngineError && error.problem.fields) || {}

export function useSubmit(): Submit {
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<unknown>(null)
  const fields = fieldsOf(error)
  return {
    busy,
    refusal: Object.keys(fields).length > 0 ? null : error,
    fields,
    clear: () => setError(null),
    async run(send) {
      if (busy) return false
      setBusy(true)
      setError(null)
      try {
        await send()
        return true
      } catch (e) {
        setError(e)
        return false
      } finally {
        setBusy(false)
      }
    },
  }
}
