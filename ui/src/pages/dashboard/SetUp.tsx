// What is still needed before mirroring can start. The Dashboard shows it until every needed step of the guide is done.
import { useQuery } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import { AppButton } from '@/components/app/button'
import { Banner, Refusal } from '@/components/app/note'
import { Loading, Nothing, TitledPanel } from '@/components/app/page'
import { StepList } from '@/components/guide/StepList'
import { nextStep, progressWords, STEP } from '@/components/guide/words'
import { guideQuery } from '@/lib/engine/guide'
import { useMe } from '@/lib/engine/live'

const Go = () => (
  <AppButton kind="primary" nativeButton={false} render={<Link to="/guide" />}>
    Open the guide
  </AppButton>
)

/** In the place of the clients, while there are none. */
export function SetUp() {
  const may = useMe().may.includes('change_settings')
  const { data: view, error, refetch } = useQuery(guideQuery(may))
  return (
    <TitledPanel title="Set-up guide" about={view ? progressWords(view.steps) : 'What is needed before mirroring can start'} end={may && <Go />}>
      {!may && <Nothing>The app has no clients yet. A person with the right “Everything” sets it up.</Nothing>}
      {may && !view && !error && <Loading rows={8} />}
      {!view && error && (
        <div className="border-t p-4">
          <Refusal error={error} title="The guide could not be read" onRetry={() => void refetch()} />
        </div>
      )}
      {view && <StepList steps={view.steps} />}
    </TitledPanel>
  )
}

/** Over the clients, when something else is still open. */
export function SetUpNote() {
  const may = useMe().may.includes('change_settings')
  const view = useQuery(guideQuery(may)).data
  const next = view && !view.is_set_up && nextStep(view.steps)
  if (!next) return null
  return (
    <Banner tone="neutral" title={`Set-up guide: ${progressWords(view.steps)}`} end={<Go />}>
      Next comes “{STEP[next.id].name}”.
    </Banner>
  )
}
