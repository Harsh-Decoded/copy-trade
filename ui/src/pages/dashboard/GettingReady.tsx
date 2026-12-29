// What is still needed before mirroring can start. The Dashboard shows it until there is a client.
import type { ReactNode } from 'react'
import { Link } from '@tanstack/react-router'
import { CircleCheckIcon, CircleMinusIcon } from 'lucide-react'
import { AppButton } from '@/components/app/button'
import { TitledPanel } from '@/components/app/page'
import { useMe } from '@/lib/engine/live'
import type { Dashboard, MarketDataView, MastersView } from '@/lib/engine/types'
import { count } from '@/lib/format'

type Solve = '/users' | '/master' | '/market-data' | '/accounts'

function Step({ done, title, about, page, name }: { done: boolean; title: string; about: ReactNode; page?: Solve; name?: string }) {
  const Icon = done ? CircleCheckIcon : CircleMinusIcon
  return (
    <li className="flex items-center gap-3 border-t px-4 py-2.5">
      <Icon role="img" aria-label={done ? 'Done' : 'Open'} className={`size-[18px] shrink-0 ${done ? 'text-success' : 'text-muted-foreground'}`} />
      <div className="min-w-0 flex-1">
        <strong className="font-medium">{title}</strong>
        <div className="text-2xs text-muted-foreground">{about}</div>
      </div>
      {page && (
        <AppButton size="small" nativeButton={false} render={<Link to={page} />}>
          Open {name}
        </AppButton>
      )}
    </li>
  )
}

const usersWords = ({ users, admins }: Dashboard): string => `${count(users, 'user')}, ${admins} of them ${admins === 1 ? 'admin' : 'admins'}`

export function GettingReady({ data, master, prices }: { data?: Dashboard; master?: MastersView; prices?: MarketDataView }) {
  const mayUsers = useMe().may.includes('manage_users')
  return (
    <TitledPanel title="Getting ready" about="What is needed before mirroring can start">
      <ol>
        <Step done title="Users" about={data ? usersWords(data) : 'Who can log in'} {...(mayUsers && { page: '/users', name: 'Users' })} />
        <Step done={!!master?.title} title="Master source" about={master?.title ?? 'Trade files, or an XTS account'} page="/master" name="Master source" />
        <Step done={!!prices?.feed} title="Market Data" about={prices?.feed ? `Log in ${prices.feed.user_id}` : 'Live prices and the daily contract list'} page="/market-data" name="Market Data" />
        <Step done={false} title="Accounts" about="The XTS log ins, and the clients with their size and master" page="/accounts" name="Accounts" />
        <Step done={false} title="Start in TEST" about="Mirrors with pretend orders. The button is at the top of this page" />
      </ol>
    </TitledPanel>
  )
}
