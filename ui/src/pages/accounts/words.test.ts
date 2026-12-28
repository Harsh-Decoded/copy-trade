import { describe, expect, it } from 'vitest'
import type { ClientView } from '@/lib/engine/types'
import { accountOf, asTyped, findClients, kindWords, newClient, noticeWords } from './words'

const TODAY = '2026-12-28'

it('says whose key it is', () => {
  expect(kindWords({ kind: 'dealer', codes: 12 })).toBe('Dealer, 12 clients')
  expect(kindWords({ kind: 'dealer', codes: 0 })).toBe('Dealer')
  expect(kindWords({ kind: 'investor', codes: 1 })).toBe('One client')
})

describe('notices', () => {
  const one = { id: 1, name: 'Office dealer' }
  it('says that the app does not fight for a key that another program uses', () => {
    const words = noticeWords({ about: 'key_taken', ...one, at: '2026-12-28T10:46:31+05:30' }, TODAY)
    expect(words.title).toBe('Another program logged in with the key of Office dealer at 10:46:31 IST')
    expect(words.text).toContain('does not log in again by itself')
  })
  it('names the day of an earlier one', () => {
    const words = noticeWords({ about: 'key_taken', ...one, at: '2026-12-24T10:46:31+05:30' }, TODAY)
    expect(words.title).toContain('24 Dec, 10:46:31 IST')
  })
  it('gives the words of the broker, and is only a warning while the app tries again', () => {
    expect(noticeWords({ about: 'key_refused', ...one, words: 'Invalid key.' }, TODAY)).toMatchObject({ tone: 'bad', text: 'Invalid key.' })
    expect(noticeWords({ about: 'no_answer', ...one, since: '2026-12-28T10:46:31+05:30', words: 'No answer.' }, TODAY).tone).toBe('warning')
  })
})

it('finds a client by name, code and log in, in any order', () => {
  const client = (name: string, account: string, log_in: string) => ({ name, account, log_in }) as ClientView
  const all = [client('Sanjay Patel', 'TC0103', 'Office dealer'), client('Meera Iyer', 'TC0201', 'Meera’s own key')]
  expect(findClients(all, 'dealer san')).toEqual([all[0]])
  expect(findClients(all, 'tc02')).toEqual([all[1]])
  expect(findClients(all, ' ')).toEqual(all)
  expect(findClients(all, 'nobody')).toEqual([])
})

it('counts a test only for the account it was made for', () => {
  const draft = { ...newClient(1), code: ' tc0103 ' }
  expect(accountOf(draft)).toBe(accountOf({ ...draft, code: 'TC0103', name: 'Another name', size: '2' }))
  expect(accountOf(draft)).not.toBe(accountOf({ ...draft, log_in_id: 2 }))
  expect(accountOf({ ...draft, is_pro: true })).toBe(accountOf({ ...draft, is_pro: true, code: '' }))
})

it('shows saved numbers as a person writes them', () => {
  const saved = { ...newClient(1), largest_position: '1950', largest_order: '', low_funds: '250000.5' }
  expect(asTyped(saved)).toMatchObject({ largest_position: '1,950', largest_order: '', low_funds: '₹2,50,000.5' })
})
