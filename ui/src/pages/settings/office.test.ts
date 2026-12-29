import { describe, expect, it } from 'vitest'
import { addressesOf, codeWords } from './office'

describe('the section Office PCs', () => {
  it('shows a port only when a person has to type it', () => {
    expect(addressesOf(['MAIN-PC', '192.168.1.10'], 47810)).toEqual(['MAIN-PC', '192.168.1.10'])
    expect(addressesOf(['MAIN-PC'], 47811)).toEqual(['MAIN-PC:47811'])
  })
  it('counts the time of a code down', () => {
    const now = Date.parse('2026-12-28T10:00:00Z')
    expect(codeWords('2026-12-28T10:09:41Z', now)).toBe('Good for 9:41 minutes')
    expect(codeWords('2026-12-28T10:00:05Z', now)).toBe('Good for 0:05 minutes')
    expect(codeWords('2026-12-28T10:00:00Z', now)).toBeNull()
  })
})
