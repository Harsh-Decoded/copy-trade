// The mark of the app (brand/mark.svg) in the colours of the window. The file is drawn into the page, not shown as a
// picture, so it can follow dark and light.
import mark from '@brand/mark.svg?raw'
import { cn } from '@/lib/utils'

export function BrandMark({ className = 'size-8' }: { className?: string }) {
  return <span aria-hidden="true" className={cn('block shrink-0', className)} dangerouslySetInnerHTML={{ __html: mark }} />
}
