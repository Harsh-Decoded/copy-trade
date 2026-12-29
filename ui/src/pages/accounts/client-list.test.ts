import { describe, expect, test } from 'vitest'
import type { ClientListCheck, ClientRowKind } from '@/lib/engine/types'
import { checkWords } from './client-list'

const check = (kinds: ClientRowKind[], rest: Partial<ClientListCheck> = {}): ClientListCheck => ({
  id: null,
  file: 'clients.xlsx',
  read_at: '2026-12-28T05:18:02Z',
  rows: kinds.map((kind, at) => ({ number: at + 2, name: `Client ${at}`, account: `TC010${at}`, kind, details: [] })),
  confirmed: 0,
  not_in_file: [],
  ...rest,
})

describe('what a client list would do', () => {
  test('new and changed rows can be saved', () => {
    const words = checkWords(check(['changed', 'same', 'changed', 'same', 'new', 'new'], { confirmed: 2, not_in_file: ['Rohan Desai'] }))
    expect(words).toEqual({
      tone: 'ok',
      title: '2 new, 2 changed, 2 the same',
      text: 'The broker confirmed the 2 new codes. Rohan Desai is not in the file and stays as it is. On and off never come from a file.',
      toSave: 4,
    })
  })

  test('one fault stops all of it', () => {
    const words = checkWords(check(['new', 'fault'], { not_in_file: ['A', 'B'] }))
    expect([words.tone, words.title, words.toSave]).toEqual(['bad', '1 row has a fault, so nothing can be saved', 0])
    expect(words.text).toContain('The other rows are fine.')
    expect(checkWords(check(['fault', 'fault'])).title).toBe('2 rows have a fault, so nothing can be saved')
  })

  test('a list without a change has nothing to save', () => {
    const words = checkWords(check(['same'], { not_in_file: ['A', 'B'] }))
    expect(words.title).toBe('This file changes nothing')
    expect(words.text).toBe('2 clients are not in the file and stay as they are. On and off never come from a file.')
  })
})
