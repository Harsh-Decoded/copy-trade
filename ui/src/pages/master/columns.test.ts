import { expect, it } from 'vitest'
import type { Layout, SegmentLook } from '@/lib/engine/types'
import { columnOf, typedErrors, typedFrom, withTyped } from './columns'

const layout = (columns: Record<string, number>, separator: Layout['separator'] = 'comma'): Layout => ({ separator, price_unit: 'rupees', columns })
const COMMA = layout({ quantity: 14, price: 15 })
const PIPE = layout({ quantity: 7, side: 6 }, 'pipe')
const LOOK: SegmentLook = {
  segment: 'bse_fo',
  name: 'BSE F&O',
  has_sample: true,
  day: '2026-12-28',
  is_today: true,
  problem: null,
  columns: 3,
  layout: 0,
  layouts: [COMMA, PIPE],
  values: [
    { value: 'quantity', name: 'Quantity', column: 14 },
    { value: 'price', name: 'Price', column: 15 },
  ],
  cells: [],
}

it('counts from 1 for the person and from 0 for the engine', () => {
  expect(typedFrom(LOOK, LOOK.layouts)).toEqual({ quantity: '15', price: '16' })
  expect(['1', ' 16 ', '0', '', '1.5', '-2', 'x'].map(columnOf)).toEqual([0, 15, null, null, null, null, null])
})

it('refuses a value without a column and two values in one', () => {
  expect(typedErrors(LOOK, { quantity: '15', price: '16' })).toEqual({})
  expect(typedErrors(LOOK, { quantity: '15', price: '15' })).toEqual({ price: 'Same column as Quantity' })
  expect(typedErrors(LOOK, { quantity: '', price: '16' })).toEqual({ quantity: 'Write a number from 1 on' })
})

it('changes only the way of writing that the file has, and keeps the other segments', () => {
  const other = { nse_fo: [COMMA] }
  expect(withTyped(other, LOOK, { quantity: '15', price: '18' })).toEqual({ ...other, bse_fo: [layout({ quantity: 14, price: 17 }), PIPE] })
})

it('leaves the usual columns out, so a later version of the app can improve them', () => {
  const changed = withTyped({}, LOOK, { quantity: '15', price: '18' })
  expect(typedFrom(LOOK, changed.bse_fo!)).toEqual({ quantity: '15', price: '18' })
  expect(withTyped(changed, LOOK, { quantity: '15', price: '16' })).toEqual({})
})
