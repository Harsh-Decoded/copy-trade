// Over a page that was opened from the set-up guide: which step it is for, and the way back.
import { useEffect } from 'react'
import { useQuery } from '@tanstack/react-query'
import { Link, useLocation } from '@tanstack/react-router'
import { ArrowLeftIcon, XIcon } from 'lucide-react'
import { StateBadge } from '@/components/app/badges'
import { AppButton } from '@/components/app/button'
import { stopFollowing, useFollowed } from '@/components/guide/following'
import { STEP } from '@/components/guide/words'
import { guideQuery } from '@/lib/engine/guide'

export function GuideStrip() {
  const id = useFollowed()
  const isGuide = useLocation({ select: (at) => at.pathname === '/guide' })
  const step = useQuery(guideQuery(id !== null)).data?.steps.find((one) => one.id === id)
  // The next person who logs in does not follow it.
  useEffect(() => stopFollowing, [])
  // Back in the guide: a page that is opened from the sidebar after that has nothing to do with the step.
  useEffect(() => {
    if (isGuide) stopFollowing()
  }, [isGuide])
  if (!id || isGuide) return null
  return (
    <aside aria-label="Set-up guide" className="flex shrink-0 flex-wrap items-center gap-2.5 rounded-lg border border-primary/50 bg-primary/10 px-3 py-1.5">
      <span className="min-w-0 flex-1">
        <strong className="font-medium">Set-up guide: {STEP[id].name}.</strong> {step?.words}
      </span>
      {step?.is_done && <StateBadge tone="ok">Done</StateBadge>}
      <AppButton size="small" kind="primary" nativeButton={false} render={<Link to="/guide" search={{ step: id }} />}>
        <ArrowLeftIcon />
        Back to the guide
      </AppButton>
      <AppButton size="small" kind="quiet" aria-label="Leave the guide" onClick={stopFollowing}>
        <XIcon />
      </AppButton>
    </aside>
  )
}
