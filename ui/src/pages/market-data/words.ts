// The sentences of the Market Data page.
import type { FeedNotice } from '@/lib/engine/types'
import { fmtWhen } from '@/lib/format'

export type NoticeWords = { tone: 'warning' | 'bad'; title: string; text: string }

export function noticeWords(notice: FeedNotice, today: string): NoticeWords {
  switch (notice.about) {
    case 'stopped':
      return {
        tone: 'bad',
        title: `No new prices since ${fmtWhen(notice.since, today)}`,
        text: 'Another program ended this log in three times within 10 minutes, so the app stopped logging in. Close the other program, then press Connect again.',
      }
    case 'key_refused':
      return { tone: 'bad', title: 'The broker refused the Market Data log in', text: notice.words }
    case 'no_answer':
      return {
        tone: 'warning',
        title: `No answer from Market Data since ${fmtWhen(notice.since, today)}`,
        text: `${notice.words} The app tries again by itself.`,
      }
  }
}

/** `0.4 seconds behind the exchange`: a clock that is wrong makes every time in the app wrong. */
export function clockWords(behindMs: number | null): string {
  if (behindMs === null) return 'Not known yet'
  const seconds = Math.abs(behindMs / 1000).toFixed(1)
  if (seconds === '0.0') return 'The same as the exchange'
  return `${seconds} seconds ${behindMs > 0 ? 'behind' : 'ahead of'} the exchange`
}
