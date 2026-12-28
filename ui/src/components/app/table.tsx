// The table of every page: heads that sort, columns that can be left out (kept on this PC), wide tables scroll inside
// their card. A page gives the columns and the rows; sorting and filtering stay with whoever holds all the rows.
import type { ReactNode } from 'react'
import { ArrowDownIcon, ArrowUpIcon, SearchIcon } from 'lucide-react'
import {
  DropdownMenu,
  DropdownMenuCheckboxItem,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { InputGroup, InputGroupAddon, InputGroupInput } from '@/components/ui/input-group'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { isStrings, usePref } from '@/lib/prefs'
import { cn } from '@/lib/utils'
import { AppButton } from './button'

export type Column<Row, Sort extends string = never> = {
  id: string
  /** Empty for a column of buttons. */
  head: string
  /** A second line in the head, such as the size of a client. */
  under?: string
  width?: string
  /** Numbers stand at the right. */
  right?: boolean
  /** Set when a press on the head sorts by it. */
  sort?: Sort
  cell: (row: Row) => ReactNode
}

export type SortState<Sort extends string> = { by: Sort; ascending: boolean }

/** A press on the sorted head turns the order around; another head starts with `first`. */
export const nextSort = <Sort extends string>(now: SortState<Sort>, by: Sort, first = true): SortState<Sort> =>
  now.by === by ? { by, ascending: !now.ascending } : { by, ascending: first }

export function DataTable<Row, Sort extends string = never>({
  label,
  columns,
  rows,
  rowKey,
  sort,
  onSort,
  onRow,
  minWidth = 600,
}: {
  label: string
  columns: Column<Row, Sort>[]
  rows: Row[]
  rowKey: (row: Row) => string | number
  sort?: SortState<Sort>
  onSort?: (by: Sort) => void
  /** A press anywhere on a row. For the keyboard the row needs a button of its own; its press comes here too. */
  onRow?: (row: Row) => void
  minWidth?: number
}) {
  return (
    <Table aria-label={label} style={{ minWidth }}>
      <TableHeader>
        <TableRow className="border-t bg-muted hover:bg-muted">
          {columns.map((c) => {
            const sorted = c.sort !== undefined && sort?.by === c.sort
            const Arrow = sort?.ascending ? ArrowUpIcon : ArrowDownIcon
            return (
              <TableHead
                key={c.id}
                scope="col"
                style={{ width: c.width }}
                aria-sort={sorted ? (sort.ascending ? 'ascending' : 'descending') : undefined}
                className={cn('h-8 px-4 text-2xs font-medium text-muted-foreground', c.right && 'text-right')}
              >
                {c.sort === undefined || !onSort ? (
                  <>
                    {c.head || <span className="sr-only">Buttons</span>}
                    {c.under && <div className="font-normal">{c.under}</div>}
                  </>
                ) : (
                  <button
                    type="button"
                    className="-mx-1 inline-flex items-center gap-1 rounded-sm px-1 hover:text-foreground"
                    onClick={() => onSort(c.sort!)}
                  >
                    {c.head}
                    {sorted && <Arrow aria-hidden="true" className="size-3" />}
                  </button>
                )}
              </TableHead>
            )
          })}
        </TableRow>
      </TableHeader>
      <TableBody>
        {rows.map((row) => (
          <TableRow key={rowKey(row)} className={cn(onRow && 'cursor-pointer')} onClick={onRow && (() => onRow(row))}>
            {columns.map((c) => (
              <TableCell key={c.id} className={cn('h-9 px-4 py-1.5 whitespace-normal', c.right && 'text-right')}>
                {c.cell(row)}
              </TableCell>
            ))}
          </TableRow>
        ))}
      </TableBody>
    </Table>
  )
}

/** The columns of a table without the ones left out on this PC, and the button that picks them. */
export function useColumns<C extends { id: string; head: string }>(table: string, all: C[]): { shown: C[]; menu: ReactNode } {
  const [left, setLeft] = usePref<string[]>(`columns.${table}`, [], isStrings)
  const shown = all.filter((c) => !left.includes(c.id))
  const menu = (
    <DropdownMenu>
      <DropdownMenuTrigger render={<AppButton />}>Columns</DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="w-44">
        <DropdownMenuGroup>
          {all.map((c) => {
            const on = !left.includes(c.id)
            return (
              <DropdownMenuCheckboxItem
                key={c.id}
                checked={on}
                closeOnClick={false}
                // One column always stays, or the table would be empty.
                disabled={on && shown.length === 1}
                onCheckedChange={(show) => setLeft(show ? left.filter((id) => id !== c.id) : [...left, c.id])}
              >
                {c.head}
              </DropdownMenuCheckboxItem>
            )
          })}
        </DropdownMenuGroup>
      </DropdownMenuContent>
    </DropdownMenu>
  )
  return { shown, menu }
}

export function SearchBox({ label, value, onChange, className }: { label: string; value: string; onChange: (text: string) => void; className?: string }) {
  return (
    <InputGroup className={cn('h-8 bg-transparent dark:bg-transparent', className)}>
      <InputGroupAddon>
        <SearchIcon />
      </InputGroupAddon>
      <InputGroupInput type="search" aria-label={label} placeholder={label} value={value} onChange={(e) => onChange(e.target.value)} className="text-xs md:text-xs" />
    </InputGroup>
  )
}
