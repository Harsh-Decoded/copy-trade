import { expect, it } from 'vitest'
import type { UserView } from '@/lib/engine/types'
import { shownUsers } from './rows'

const NOW = Date.parse('2026-12-28T05:20:00Z')
const user = (user_id: string, name: string, over: Partial<UserView> = {}): UserView => ({
  user_id,
  name,
  right: 'daily_work',
  state: 'on',
  locked_until: null,
  must_change: false,
  last_login_at: null,
  version: 1,
  ...over,
})
const USERS = [
  user('vikram', 'Vikram Shah', { locked_until: '2026-12-28T05:22:00Z', last_login_at: '2026-12-28T05:15:10Z' }),
  user('kiran', 'Kiran Patel', { state: 'switched_off' }),
  user('asha', 'Asha Mehta', { right: 'everything', last_login_at: '2026-12-28T05:11:05Z' }),
]
const ids = (search: string, by: Parameters<typeof shownUsers>[2]['by'], ascending = true) =>
  shownUsers(USERS, search, { by, ascending }, NOW).map((u) => u.user_id)

it('sorts by every column, both ways', () => {
  expect(ids('', 'user_id')).toEqual(['asha', 'kiran', 'vikram'])
  expect(ids('', 'name', false)).toEqual(['vikram', 'kiran', 'asha'])
  expect(ids('', 'right')).toEqual(['asha', 'kiran', 'vikram'])
  expect(ids('', 'state')).toEqual(['asha', 'vikram', 'kiran'])
  expect(ids('', 'last', false)).toEqual(['vikram', 'asha', 'kiran'])
})

it('finds in the ID, the name, the right and the state', () => {
  expect(ids('PATEL', 'user_id')).toEqual(['kiran'])
  expect(ids('everything', 'user_id')).toEqual(['asha'])
  expect(ids('locked', 'user_id')).toEqual(['vikram'])
  expect(ids('nobody', 'user_id')).toEqual([])
})

it('leaves the list it was given as it is', () => {
  ids('', 'user_id')
  expect(USERS[0]?.user_id).toBe('vikram')
})
