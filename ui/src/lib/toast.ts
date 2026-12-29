// A short message in the corner, for what has no form or page of its own to stand in.
import { toast as manager } from '@/components/ui/toast'

export function toastFailure(title: string, error: unknown) {
  const description = error instanceof Error ? error.message : String(error)
  manager.add({ title, description, type: 'error', priority: 'high', timeout: 12_000 })
}

export function toastDone(title: string, description?: string) {
  manager.add({ title, description, type: 'success', timeout: 6_000 })
}
