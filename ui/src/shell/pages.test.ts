import { expect, it } from 'vitest'
import type { Permission } from '@/lib/engine/types'
import { pagesFor } from './pages'

const open = (may: Permission[]) => pagesFor(may).flatMap(({ pages }) => pages.filter((p) => p.path).map((p) => p.name))

it('shows Users only to a person who may manage users', () => {
  expect(open(['see_pages', 'manage_users'])).toEqual(['Dashboard', 'Logs and actions', 'Users'])
  expect(open(['see_pages', 'own_account', 'daily_work'])).toEqual(['Dashboard', 'Logs and actions'])
})
