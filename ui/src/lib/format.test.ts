import { describe, expect, it } from 'vitest'
import { capital, count, fmtClock, fmtDate, fmtDayTime, fmtLongDay, fmtPickedDay, fmtTimeMs, istDay, price, signed, signedMoney, signedRupees, toMs } from './format'

const AT = '2026-12-28T05:20:31.204987Z'

describe('every time is shown in IST', () => {
  it('writes clocks and days', () => {
    expect(fmtClock(AT)).toBe('10:50:31 IST')
    expect(fmtTimeMs(AT)).toBe('10:50:31.204')
    expect(fmtDate(AT)).toBe('Mon 28 Dec 2026')
    expect(fmtDayTime(AT)).toBe('28 Dec, 10:50:31')
  })

  it('turns the day at midnight in India, not at midnight UTC', () => {
    expect(istDay('2026-12-28T18:29:59Z')).toBe('2026-12-28')
    expect(istDay('2026-12-28T18:30:00Z')).toBe('2026-12-29')
  })

  it('reads times with any number of digits after the second', () => {
    expect(toMs('2026-12-28T05:20:31Z')).toBe(toMs('2026-12-28T10:50:31.000000000+05:30'))
  })
})

it('names a picked day', () => {
  expect(fmtPickedDay('2026-12-28', '2026-12-28')).toBe('Today, Mon 28 Dec')
  expect(fmtPickedDay('2026-12-27', '2026-12-28')).toBe('Sun 27 Dec')
  expect(fmtPickedDay('2025-12-31', '2026-01-01')).toBe('Wed 31 Dec 2025')
})

it('counts in words', () => {
  expect(count(1, 'user')).toBe('1 user')
  expect(count(123456, 'action')).toBe('1,23,456 actions')
})

it('writes prices from the exact number and positions with their sign', () => {
  expect(['84.35', '25948.20', '1482.3', '12345678', '0.05'].map(price)).toEqual(['84.35', '25,948.20', '1,482.3', '1,23,45,678', '0.05'])
  expect([1250, -65, 0, 123456].map(signed)).toEqual(['+1,250', '−65', '0', '+1,23,456'])
  expect(capital('not set up')).toBe('Not set up')
})

it('writes a result to the paisa with its sign, and a day in full', () => {
  expect(['4120.50', '-527.75', '0.00', '-1234567.05', '0.40'].map(signedMoney)).toEqual(['+4,120.50', '−527.75', '0.00', '−12,34,567.05', '+0.40'])
  expect(fmtLongDay('2026-12-28')).toBe('Monday 28 December 2026')
})

it('writes a result in whole rupees with its sign', () => {
  expect(['-5020.50', '1234567.89', '-0.40', '0.00'].map(signedRupees)).toEqual(['−₹5,020', '+₹12,34,567', '₹0', '₹0'])
})
