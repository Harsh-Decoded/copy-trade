import { describe, expect, it } from 'vitest'
import type { Connection } from '@/lib/engine/office'
import { troubleOf } from './connection'

describe('no main PC', () => {
  it('names the address that is tried and what helps', () => {
    const helps = (connection: Connection) => troubleOf(connection, 'MAIN-PC').helps
    expect(helps({ is: 'looking' })).toBe('wait')
    expect(helps({ is: 'lost', since: '2026-12-28T05:20:31Z' })).toBe('address')
    expect(helps({ is: 'not_let_in', words: 'It was removed.' })).toBe('code')
    expect(helps({ is: 'other_version', words: '' })).toBe('install')
    expect(troubleOf({ is: 'other_pc' }, 'MAIN-PC').words).toContain('MAIN-PC')
  })
  it('gives the words of the engine', () => {
    expect(troubleOf({ is: 'not_reached', words: 'Nobody answers at MAIN-PC.' }, 'MAIN-PC').words).toMatch(/^Nobody answers at MAIN-PC\./)
  })
})
