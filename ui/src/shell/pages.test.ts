import { expect, it } from 'vitest'
import type { Permission } from '@/lib/engine/types'
import { pagesFor } from './pages'

const open = (may: Permission[]) => pagesFor(may).flatMap(({ pages }) => pages.filter((p) => p.path).map((p) => p.name))

it('shows Users only to a person who may manage users', () => {
  const everyone = ['Dashboard', 'Positions', 'Orders', 'Risk', 'Reports', 'Logs and actions', 'Accounts', 'Master source', 'Market Data', 'Instruments', 'Settings']
  expect(open(['see_pages', 'manage_users'])).toEqual([...everyone, 'Users'])
  expect(open(['see_pages', 'own_account', 'daily_work'])).toEqual(everyone)
})
