// The small pickers above a table: a day, and one of a few choices.
import { useState, type ReactNode } from 'react'
import { CalendarIcon, ChevronDownIcon } from 'lucide-react'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'
import { fmtPickedDay } from '@/lib/format'
import { AppButton } from './button'

/** `today` moves on at midnight; null is every day. */
export type PickedDay = 'today' | string | null

export const dayOf = (picked: PickedDay, today: string): string | null => (picked === 'today' ? today : picked)

const PICK = 'px-2.5 font-normal bg-transparent dark:bg-transparent'

export function DayPicker({
  value,
  onChange,
  today,
  first,
  everyDay,
}: {
  value: PickedDay
  onChange: (day: PickedDay) => void
  today: string
  /** The first day that has anything. */
  first?: string
  /** Offers all days together. */
  everyDay: boolean
}) {
  const [open, setOpen] = useState(false)
  const day = dayOf(value, today)
  const pick = (next: PickedDay) => {
    onChange(next)
    setOpen(false)
  }
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger render={<AppButton className={PICK} />}>
        <CalendarIcon />
        {day ? fmtPickedDay(day, today) : 'All days'}
        <ChevronDownIcon className="size-3.5" />
      </PopoverTrigger>
      <PopoverContent align="start" className="w-52 gap-2 p-2">
        <AppButton kind="quiet" className="justify-start" onClick={() => pick('today')}>
          Today
        </AppButton>
        {everyDay && (
          <AppButton kind="quiet" className="justify-start" onClick={() => pick(null)}>
            All days
          </AppButton>
        )}
        <label className="grid gap-1 border-t px-1 pt-2 text-2xs text-muted-foreground">
          Another day
          <input
            type="date"
            value={day ?? ''}
            min={first}
            max={today}
            // A day typed with the keyboard passes through half-typed years, which the field gives as an empty value.
            onChange={(e) => e.target.value && onChange(e.target.value === today ? 'today' : e.target.value)}
            onKeyDown={(e) => e.key === 'Enter' && setOpen(false)}
            className="h-8 rounded-md border border-input bg-transparent px-2 text-xs text-foreground"
          />
        </label>
      </PopoverContent>
    </Popover>
  )
}

export function ChoicePicker({
  label,
  icon,
  value,
  onChange,
  choices,
}: {
  label: string
  icon?: ReactNode
  value: string
  onChange: (value: string) => void
  choices: { value: string; words: string }[]
}) {
  return (
    <DropdownMenu>
      <DropdownMenuTrigger render={<AppButton className={PICK} aria-label={`${label}: ${choices.find((c) => c.value === value)?.words}`} />}>
        {icon}
        {choices.find((c) => c.value === value)?.words}
        <ChevronDownIcon className="size-3.5" />
      </DropdownMenuTrigger>
      <DropdownMenuContent className="max-h-80 w-52">
        <DropdownMenuRadioGroup value={value} onValueChange={(v) => onChange(v as string)}>
          {choices.map((c) => (
            <DropdownMenuRadioItem key={c.value} value={c.value} closeOnClick>
              {c.words}
            </DropdownMenuRadioItem>
          ))}
        </DropdownMenuRadioGroup>
      </DropdownMenuContent>
    </DropdownMenu>
  )
}
