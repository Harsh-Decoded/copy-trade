// The steps of the set-up guide with what the app found. Each one opens its step.
import { Link } from '@tanstack/react-router'
import { CircleCheckIcon } from 'lucide-react'
import { StateBadge } from '@/components/app/badges'
import type { GuideStep, StepId } from '@/lib/engine/guide'
import { cn } from '@/lib/utils'
import { nextStep, STEP } from './words'

function Row({ step, n, isShown, isNext }: { step: GuideStep; n: number; isShown: boolean; isNext: boolean }) {
  return (
    <li>
      <Link
        to="/guide"
        search={{ step: step.id }}
        aria-current={isShown ? 'step' : undefined}
        className={cn('flex items-center gap-3 border-t px-4 py-2.5 hover:bg-accent focus-visible:-outline-offset-2', isShown && 'bg-primary/10 shadow-[inset_3px_0_0_var(--primary)]')}
      >
        {step.is_done ? (
          <CircleCheckIcon aria-hidden="true" className="size-[18px] shrink-0 text-success" />
        ) : (
          <span aria-hidden="true" className={cn('grid size-[18px] shrink-0 place-items-center rounded-full border border-current text-[0.625rem]', isNext ? 'text-primary' : 'text-muted-foreground')}>
            {n}
          </span>
        )}
        <span className="min-w-0 flex-1">
          <strong className="block font-medium">{STEP[step.id].name}</strong>
          <span className="block text-2xs break-words text-muted-foreground">{step.words}</span>
        </span>
        {step.is_done ? <StateBadge tone="ok">Done</StateBadge> : isNext && <StateBadge tone="neutral">Now</StateBadge>}
      </Link>
    </li>
  )
}

export function StepList({ steps, shown }: { steps: GuideStep[]; shown?: StepId }) {
  const next = nextStep(steps)
  return (
    <ol>
      {steps.map((step, i) => (
        <Row key={step.id} step={step} n={i + 1} isShown={step.id === shown} isNext={step === next} />
      ))}
    </ol>
  )
}
