// The step whose page a person opened from the set-up guide. While it is set, every page shows the way back.
import type { StepId } from '@/lib/engine/guide'
import { createStore, useStore } from '@/lib/store'

const step = createStore<StepId | null>(null)

export const follow = (id: StepId) => step.set(id)
export const stopFollowing = () => step.set(null)
export const useFollowed = (): StepId | null => useStore(step)
