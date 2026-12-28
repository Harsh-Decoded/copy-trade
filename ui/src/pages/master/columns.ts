// The columns form as it is typed: numbers from 1 for the person, from 0 for the engine.
import type { Columns, Layout, Segment, SegmentLook } from '@/lib/engine/types'

export type Typed = Record<string, string>

/** The layouts in use for a segment: the changed ones, else the usual ones. */
export const layoutsOf = (look: SegmentLook, columns: Columns): Layout[] => columns[look.segment] ?? look.layouts

export function typedFrom(look: SegmentLook, layouts: Layout[]): Typed {
  const columns = layouts[look.layout]?.columns ?? {}
  return Object.fromEntries(look.values.map((v) => [v.value, String((columns[v.value] ?? v.column) + 1)]))
}

/** Counted from 0; null while it is no number. */
export function columnOf(typed: string | undefined): number | null {
  const text = typed?.trim() ?? ''
  return /^\d{1,4}$/.test(text) && Number(text) > 0 ? Number(text) - 1 : null
}

/** What is wrong, value by value. The engine checks the same again. */
export function typedErrors(look: SegmentLook, typed: Typed): Record<string, string> {
  const errors: Record<string, string> = {}
  const taken = new Map<number, string>()
  for (const { value, name } of look.values) {
    const column = columnOf(typed[value])
    if (column === null) errors[value] = 'Write a number from 1 on'
    else if (taken.has(column)) errors[value] = `Same column as ${taken.get(column)}`
    else taken.set(column, name)
  }
  return errors
}

/** The columns with the typed ones of one segment in them; the usual ones are left out. */
export function withTyped(columns: Columns, look: SegmentLook, typed: Typed): Columns {
  const layouts = layoutsOf(look, columns).map((layout, place) =>
    place === look.layout ? { ...layout, columns: Object.fromEntries(look.values.map((v) => [v.value, columnOf(typed[v.value]) ?? v.column])) } : layout,
  )
  const usual = layouts.every((layout, place) => sameColumns(layout, look.layouts[place]))
  const rest = Object.fromEntries(Object.entries(columns).filter(([segment]) => segment !== look.segment)) as Columns
  return usual ? rest : { ...rest, [look.segment]: layouts }
}

const sameColumns = (a: Layout, b: Layout | undefined): boolean =>
  !!b && Object.keys(b.columns).every((value) => a.columns[value] === b.columns[value])

export const changedSegments = (columns: Columns): Segment[] => Object.keys(columns) as Segment[]
