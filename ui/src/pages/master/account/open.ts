// The dialogs of a master that is one XTS account; the page holds which one is open.
import type { AccountRead } from '@/lib/engine/account-source'

export type AccountOpen =
  | { dialog: 'account' }
  | { dialog: 'account_read'; read: AccountRead }
  | { dialog: 'account_files' }
  | { dialog: 'account_decide'; about: 'different' | 'missing' }
  | { dialog: 'account_go_on' }
