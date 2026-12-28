// The order and the search of the Users table. Every user is in the window, so both work here.
import type { SortState } from '@/components/app/table'
import type { UserView } from '@/lib/engine/types'
import { isLocked, RIGHTS, rightWords, userState } from '@/lib/engine/words'

export type UserSort = 'user_id' | 'name' | 'right' | 'state' | 'last'

/** On, then locked, then switched off. */
const stateRank = (u: UserView, now: number): number => (u.state === 'switched_off' ? 2 : isLocked(u, now) ? 1 : 0)
const rightRank = (u: UserView): number => RIGHTS.findIndex((r) => r.value === u.right)

const COMPARE: Record<UserSort, (a: UserView, b: UserView, now: number) => number> = {
  user_id: (a, b) => a.user_id.localeCompare(b.user_id),
  name: (a, b) => a.name.localeCompare(b.name),
  right: (a, b) => rightRank(a) - rightRank(b),
  state: (a, b, now) => stateRank(a, now) - stateRank(b, now),
  last: (a, b) => (a.last_login_at ?? '').localeCompare(b.last_login_at ?? ''),
}

export function shownUsers(users: UserView[], search: string, sort: SortState<UserSort>, now: number): UserView[] {
  const wanted = search.trim().toLowerCase()
  const found = users.filter((u) =>
    [u.user_id, u.name, rightWords(u.right), userState(u, now).words].some((text) => text.toLowerCase().includes(wanted)),
  )
  const turn = sort.ascending ? 1 : -1
  return found.sort((a, b) => turn * COMPARE[sort.by](a, b, now) || a.user_id.localeCompare(b.user_id))
}
