import { useState, type ReactNode } from 'react'
import { useQuery } from '@tanstack/react-query'
import { LockIcon, PlusIcon } from 'lucide-react'
import { StateBadge } from '@/components/app/badges'
import { AppButton } from '@/components/app/button'
import { Refusal } from '@/components/app/note'
import { Loading, Nothing, PageHead, TitledPanel } from '@/components/app/page'
import { DataTable, nextSort, SearchBox, type Column, type SortState } from '@/components/app/table'
import { useNow } from '@/hooks/use-now'
import { engine } from '@/lib/engine/api'
import { useCanSave, useMe } from '@/lib/engine/live'
import { usersQuery } from '@/lib/engine/queries'
import type { UserView } from '@/lib/engine/types'
import { isLocked, RIGHTS, rightWords, userState } from '@/lib/engine/words'
import { count, fmtDayTime } from '@/lib/format'
import { toastFailure } from '@/lib/toast'
import { cn } from '@/lib/utils'
import { ChangeUserDialog } from './ChangeUserDialog'
import { NewUserDialog } from './NewUserDialog'
import { shownUsers, type UserSort } from './rows'

function Greyed({ user, className, children }: { user: UserView; className?: string; children: ReactNode }) {
  return <span className={cn(className, user.state === 'switched_off' && 'text-muted-foreground')}>{children}</span>
}

function UsersPanel({ onChange }: { onChange: (user: UserView) => void }) {
  const { data, error, isPending, refetch } = useQuery(usersQuery)
  const canSave = useCanSave()
  const now = useNow(1000)
  const [search, setSearch] = useState('')
  const [sort, setSort] = useState<SortState<UserSort> | null>(null)

  const unlock = (user: UserView) =>
    void engine
      .changeUser({ user_id: user.user_id, version: user.version }, { kind: 'unlock' })
      .catch((e: unknown) => toastFailure(`${user.user_id} was not unlocked`, e))

  const columns: Column<UserView, UserSort>[] = [
    {
      id: 'user_id',
      head: 'User ID',
      width: '15%',
      sort: 'user_id',
      cell: (u) => (
        <Greyed user={u} className={u.state === 'on' ? 'font-medium' : undefined}>
          {u.user_id}
        </Greyed>
      ),
    },
    { id: 'name', head: 'Name', width: '20%', sort: 'name', cell: (u) => <Greyed user={u}>{u.name}</Greyed> },
    { id: 'right', head: 'Right', width: '15%', sort: 'right', cell: (u) => <Greyed user={u}>{rightWords(u.right)}</Greyed> },
    {
      id: 'state',
      head: 'State',
      width: '18%',
      sort: 'state',
      cell: (u) => {
        const { words, tone } = userState(u, now)
        return <StateBadge tone={tone}>{words}</StateBadge>
      },
    },
    {
      id: 'last',
      head: 'Last log in (IST)',
      width: '17%',
      sort: 'last',
      cell: (u) =>
        u.last_login_at ? (
          <Greyed user={u} className="font-mono text-[0.78125rem] whitespace-nowrap">
            {fmtDayTime(u.last_login_at)}
          </Greyed>
        ) : (
          <span className="text-muted-foreground">Never</span>
        ),
    },
    {
      id: 'buttons',
      head: '',
      cell: (u) => (
        <span className="inline-flex gap-1.5">
          <AppButton size="small" disabled={!canSave} aria-label={`Change ${u.user_id}`} onClick={() => onChange(u)}>
            Change
          </AppButton>
          {isLocked(u, now) && (
            <AppButton size="small" disabled={!canSave} aria-label={`Unlock ${u.user_id}`} onClick={() => unlock(u)}>
              <LockIcon />
              Unlock
            </AppButton>
          )}
        </span>
      ),
    },
  ]
  // Until a head is pressed the users stand in the order they were added.
  const rows = data && (sort || search ? shownUsers(data, search, sort ?? { by: 'user_id', ascending: true }, now) : data)
  return (
    <TitledPanel
      title={data ? count(data.length, 'user') : 'Users'}
      about="One admin always stays"
      end={<SearchBox label="Find a user" value={search} onChange={setSearch} className="w-60" />}
    >
      {error && canSave && (
        <div className="px-4 pb-4">
          <Refusal error={error} title="The users could not be read" onRetry={() => void refetch()} />
        </div>
      )}
      {isPending && <Loading rows={4} />}
      {rows &&
        (rows.length > 0 ? (
          <DataTable
            label="Users"
            columns={columns}
            rows={rows}
            rowKey={(u) => u.user_id}
            sort={sort ?? undefined}
            onSort={(by) => setSort(sort ? nextSort(sort, by) : { by, ascending: true })}
            minWidth={760}
          />
        ) : (
          <Nothing>No user fits “{search}”.</Nothing>
        ))}
    </TitledPanel>
  )
}

function UsersContent() {
  const canSave = useCanSave()
  const [open, setOpen] = useState<'new' | UserView | null>(null)
  const close = () => setOpen(null)
  return (
    <>
      <PageHead title="Users" about="Who can log in, and what each person may do. Only admins see this page.">
        <AppButton kind="primary" disabled={!canSave} onClick={() => setOpen('new')}>
          <PlusIcon />
          New user
        </AppButton>
      </PageHead>
      <UsersPanel onChange={setOpen} />
      <TitledPanel title="What each right allows" about="A button that a person may not press is not shown to them">
        <ul>
          {RIGHTS.map((r) => (
            <li key={r.value} className="grid grid-cols-[110px_minmax(0,1fr)] gap-3 border-t px-4 py-2.5">
              <strong className="font-medium">{r.words}</strong>
              <span className="text-muted-foreground">{r.allows}</span>
            </li>
          ))}
        </ul>
      </TitledPanel>
      {open === 'new' && <NewUserDialog onClose={close} />}
      {open && open !== 'new' && <ChangeUserDialog user={open} onClose={close} />}
    </>
  )
}

export function UsersPage() {
  const me = useMe()
  if (me.may.includes('manage_users')) return <UsersContent />
  return <PageHead title="Users" about="Only a person with the right “Everything” sees this page." />
}
