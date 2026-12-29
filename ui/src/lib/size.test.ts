import { describe, expect, it } from 'vitest'
import { fileSize } from './size'

describe('fileSize', () => {
  it.each([
    [0, '0 kB'],
    [5, '1 kB'],
    [61_400, '61 kB'],
    [999_600, '1.0 MB'],
    [4_600_000, '4.6 MB'],
    [61_000_000, '61 MB'],
    [1_800_000_000_000, '1.8 TB'],
  ])('writes %i bytes as %s', (bytes, words) => expect(fileSize(bytes)).toBe(words))
})
