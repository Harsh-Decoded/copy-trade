// The sentences of the Accounts page.
import type { AccountsNotice, ClientDraft, ClientView, LogInView, Product } from '@/lib/engine/types'
import { count, fmtWhen, price } from '@/lib/format'

export const PRODUCTS: { value: Product; words: string }[] = [
  { value: 'nrml', words: 'NRML' },
  { value: 'mis', words: 'MIS' },
  { value: 'cnc', words: 'CNC' },
]

/** `Dealer, 12 clients`. The broker of some dealers names no clients. */
export function kindWords({ kind, codes }: Pick<LogInView, 'kind' | 'codes'>): string {
  if (kind === 'investor') return 'One client'
  return codes > 0 ? `Dealer, ${count(codes, 'client')}` : 'Dealer'
}

export type NoticeWords = { tone: 'warning' | 'bad'; title: string; text: string }

export function noticeWords(notice: AccountsNotice, today: string): NoticeWords {
  switch (notice.about) {
    case 'key_taken':
      return {
        tone: 'bad',
        title: `Another program logged in with the key of ${notice.name} at ${fmtWhen(notice.at, today)}`,
        text: 'XTS ended this app’s log in. The app does not log in again by itself, so that the two do not push each other out. Close the other program first.',
      }
    case 'key_refused':
      return { tone: 'bad', title: `The broker refused the log in of ${notice.name}`, text: notice.words }
    case 'no_answer':
      return {
        tone: 'warning',
        title: `No answer for ${notice.name} since ${fmtWhen(notice.since, today)}`,
        text: `${notice.words} The app tries again by itself.`,
      }
  }
}

/** Every typed word is in the name, the code or the name of the log in. */
export function findClients(clients: ClientView[], text: string): ClientView[] {
  const words = text.toLowerCase().split(/\s+/).filter(Boolean)
  return clients.filter((c) => words.every((word) => `${c.name} ${c.account} ${c.log_in}`.toLowerCase().includes(word)))
}

export const newClient = (log_in_id: number): ClientDraft => ({
  id: null,
  log_in_id,
  name: '',
  is_pro: false,
  code: '',
  size_kind: 'times',
  size: '1',
  rounding: 'down',
  at_least_one_lot: false,
  largest_position: '',
  largest_order: '',
  segments: ['nse_fo', 'bse_fo', 'nse_cash', 'bse_cash'],
  products: ['nrml', 'mis', 'cnc'],
  other_product: null,
  low_funds: '₹10,000',
  version: null,
})

/** The saved numbers as a person writes them: `1950` as `1,950`, `10000` as `₹10,000`. */
export function asTyped(saved: ClientDraft): ClientDraft {
  const units = (exact: string) => (exact ? price(exact) : '')
  return { ...saved, largest_position: units(saved.largest_position), largest_order: units(saved.largest_order), low_funds: `₹${price(saved.low_funds)}` }
}

/** Which account at the broker the form means; a test counts only for it. */
export const accountOf = (draft: ClientDraft): string =>
  `${draft.log_in_id} ${draft.is_pro ? 'PRO' : draft.code.trim().toUpperCase()}`
