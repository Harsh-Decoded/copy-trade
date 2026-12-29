// Office PCs (part 10): what the main PC tells about them, and how this PC is connected when it is one of them.
import { queryOptions } from '@tanstack/react-query'
import { call, shell } from './api'

/** How this office PC stands with the main PC. */
export type Connection =
  | { is: 'looking' }
  | { is: 'connected' }
  | { is: 'lost'; since: string }
  | { is: 'not_reached'; words: string }
  | { is: 'other_pc' }
  | { is: 'not_let_in'; words: string }
  | { is: 'other_version'; words: string }

/** An office PC without its main PC: nobody can log in. */
export type NoMainPc = { state: 'no_main_pc'; pc: string; main_pc: string; connection: Connection }

/** What a running window knows of its own connection. Null on the main PC. */
export type OfficePc = {
  pc: string
  main_pc: string
  /** Set while the main PC is not heard. */
  lost_since: string | null
}

export type ListedPc = {
  id: number
  name: string
  added_at: string
  added_by: string
  last_seen_at: string
  is_connected: boolean
  address: string | null
  /** Who is logged in there. */
  user: string | null
  is_this_one: boolean
}

export type OfficeView = {
  is_on: boolean
  port: number
  version: number
  /** The name of the main PC in the network, when Windows says it. */
  pc_name: string | null
  addresses: string[]
  /** Why nobody gets in although it is switched on. */
  trouble: string | null
  code: { name: string; until: string } | null
  pcs: ListedPc[]
  /** Everything here is changed at the main PC. */
  is_main_pc: boolean
}

export type NewCode = { code: string; until: string }

export const office = {
  overview: () => call<OfficeView>('office_overview'),
  switch: (on: boolean) => call<OfficeView>('office_switch', { on }),
  savePort: (port: string, version: number) => call<OfficeView>('office_save_port', { port, version }),
  /** The code is shown once and never again. */
  add: (name: string) => call<NewCode>('office_add', { name }),
  cancelCode: () => call<OfficeView>('office_cancel_code'),
  remove: (id: number) => call<OfficeView>('office_remove', { id }),

  /** The four of this PC as an office PC. The app starts again after the first and the last one. */
  connect: (form: { address: string; code: string }) => shell<void>('office_connect', { form }),
  changeAddress: (address: string) => shell<void>('office_change_address', { address }),
  tryNow: () => shell<void>('office_try_now'),
  forget: () => shell<void>('office_forget'),
}

export const officeQuery = queryOptions({ queryKey: ['office'], queryFn: office.overview })
