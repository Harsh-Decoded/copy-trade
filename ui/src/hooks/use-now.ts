// The time now, kept current: read again every `everyMs`, for the clock at the bottom and the end of a lock.
import { useEffect, useState } from 'react'

/** Milliseconds since the epoch, read again every `everyMs`. */
export function useNow(everyMs: number): number {
  const [now, setNow] = useState(() => Date.now())
  useEffect(() => {
    const id = setInterval(() => setNow(Date.now()), everyMs)
    return () => clearInterval(id)
  }, [everyMs])
  return now
}
