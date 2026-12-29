// Every page of the app in the order of the list at the left. A page without a path is planned: it is named, so everyone
// sees what comes, but it cannot be opened.
import {
  FileChartColumnIcon,
  FileTextIcon,
  LayoutDashboardIcon,
  ListIcon,
  ReceiptTextIcon,
  ShieldAlertIcon,
  SlidersHorizontalIcon,
  TextAlignStartIcon,
  TrendingUpIcon,
  UserIcon,
  UsersIcon,
  type LucideIcon,
} from 'lucide-react'
import type { Permission } from '@/lib/engine/types'

export type PagePath =
  | '/'
  | '/positions'
  | '/orders'
  | '/risk'
  | '/reports'
  | '/settings'
  | '/logs'
  | '/accounts'
  | '/master'
  | '/market-data'
  | '/instruments'
  | '/users'
export type Page = { name: string; icon: LucideIcon; path?: PagePath; needs?: Permission }

export const PAGES: { group: string; pages: Page[] }[] = [
  {
    group: 'Mirroring',
    pages: [
      { name: 'Dashboard', icon: LayoutDashboardIcon, path: '/' },
      { name: 'Positions', icon: TextAlignStartIcon, path: '/positions' },
      { name: 'Orders', icon: ReceiptTextIcon, path: '/orders' },
      { name: 'Risk', icon: ShieldAlertIcon, path: '/risk' },
    ],
  },
  {
    group: 'Records',
    pages: [
      { name: 'Reports', icon: FileChartColumnIcon, path: '/reports' },
      { name: 'Logs and actions', icon: ListIcon, path: '/logs' },
    ],
  },
  {
    group: 'Connections',
    pages: [
      { name: 'Accounts', icon: UsersIcon, path: '/accounts' },
      { name: 'Master source', icon: FileTextIcon, path: '/master' },
      { name: 'Market Data', icon: TrendingUpIcon, path: '/market-data' },
      { name: 'Instruments', icon: ReceiptTextIcon, path: '/instruments' },
    ],
  },
  {
    group: 'Settings',
    pages: [
      { name: 'Settings', icon: SlidersHorizontalIcon, path: '/settings' },
      { name: 'Users', icon: UserIcon, path: '/users', needs: 'manage_users' },
    ],
  },
]

/** The list for one person: a page that the right does not open is left out. */
export const pagesFor = (may: Permission[]) =>
  PAGES.map(({ group, pages }) => ({ group, pages: pages.filter((p) => !p.needs || may.includes(p.needs)) }))
