// The set-up guide: one step after the other until the app can start in TEST. Every step opens the real page, so no form
// is there twice, and the engine says what is done.
import type { ReactNode } from 'react'
import { useQuery } from '@tanstack/react-query'
import { Link, useSearch } from '@tanstack/react-router'
import { DownloadIcon } from 'lucide-react'
import { AppButton } from '@/components/app/button'
import { Banner, Refusal } from '@/components/app/note'
import { Loading, Nothing, PageHead, Panel, TitledPanel } from '@/components/app/page'
import { follow, stopFollowing } from '@/components/guide/following'
import { StepList } from '@/components/guide/StepList'
import { nextStep, progressWords, STEP } from '@/components/guide/words'
import { useSubmit } from '@/hooks/use-submit'
import { engine } from '@/lib/engine/api'
import { guide, guideQuery, type GuideStep, type GuideView, type StepId } from '@/lib/engine/guide'
import { useCanSave, useMe } from '@/lib/engine/live'
import { toastDone, toastFailure } from '@/lib/toast'

/** The address names the step, so that a page can send the person back to it. An unknown one opens the next open step. */
export const guideSearch = (search: Record<string, unknown>): { step?: StepId } => {
  const step = search.step
  return typeof step === 'string' && step in STEP ? { step: step as StepId } : {}
}

function EmptyList() {
  const canSave = useCanSave()
  const { busy, run } = useSubmit()
  const save = async () => {
    try {
      const file = await engine.saveClientList(true)
      if (file) toastDone(`Saved ${file}`, 'Fill it in, then press Load list on the page Accounts.')
    } catch (e) {
      toastFailure('The list was not saved', e)
    }
  }
  return (
    <AppButton busy={busy} disabled={!canSave} onClick={() => void run(save)}>
      <DownloadIcon />
      Save an empty client list
    </AppButton>
  )
}

/** The real page of a step. The page shows the way back while the step is followed. */
function Open({ step, nextOpen }: { step: GuideStep; nextOpen: boolean }) {
  const kind = nextOpen && !step.is_done ? 'primary' : 'outline'
  const button = (words: string, link: ReactNode, onOpen?: () => void) => (
    <AppButton
      kind={kind}
      nativeButton={false}
      render={link as React.ReactElement<Record<string, unknown>>}
      onClick={() => {
        follow(step.id)
        onOpen?.()
      }}
    >
      {words}
    </AppButton>
  )
  switch (step.id) {
    case 'users':
      return button('Open Users', <Link to="/users" />)
    case 'master':
      return button('Open Master source', <Link to="/master" />)
    case 'log_in':
      return button('Open Accounts', <Link to="/accounts" />)
    case 'clients':
      return step.needs_first ? null : (
        <>
          {button('Open Accounts', <Link to="/accounts" />)}
          <EmptyList />
        </>
      )
    case 'market_data':
      return button('Open Market Data', <Link to="/market-data" />)
    case 'rules':
      return button('Open the rules', <Link to="/settings" search={{ section: 'mirroring' }} />, () =>
        void guide.rulesSeen().catch((e: unknown) => toastFailure('The guide does not know that you looked at the rules', e)),
      )
    case 'end_of_day':
      return (
        <>
          {button('Open Backup', <Link to="/settings" search={{ section: 'backup' }} />)}
          <AppButton nativeButton={false} render={<Link to="/settings" search={{ section: 'end-of-day' }} />} onClick={() => follow(step.id)}>
            Open End of day
          </AppButton>
          <AppButton nativeButton={false} render={<Link to="/settings" search={{ section: 'this-pc' }} />} onClick={() => follow(step.id)}>
            Open This PC
          </AppButton>
        </>
      )
    case 'start':
      return (
        <AppButton kind="primary" nativeButton={false} render={<Link to="/" />} onClick={stopFollowing}>
          Open the Dashboard
        </AppButton>
      )
  }
}

/** What the app found of this step, and what else a person should know about it. */
function Found({ step, view }: { step: GuideStep; view: GuideView }) {
  if (step.id === 'start') return <StartFound step={step} view={view} />
  if (step.needs_first) {
    return (
      <Banner
        tone="warning"
        title={`First the step “${STEP[step.needs_first].name}”`}
        end={
          <AppButton size="small" kind="primary" nativeButton={false} render={<Link to="/guide" search={{ step: step.needs_first }} />}>
            Go to that step
          </AppButton>
        }
      >
        A client trades through an XTS log in, and there is none yet.
      </Banner>
    )
  }
  return (
    <>
      <Banner tone={step.is_done ? 'ok' : 'neutral'} title={step.is_done ? 'This step is done' : step.words}>
        {step.is_done ? step.words : STEP[step.id].done_when}
      </Banner>
      {step.id === 'end_of_day' && !view.has_second_folder && (
        <Banner tone="warning" title="There is no second folder for the backups yet">
          If the main PC breaks, its backups are gone too. A folder on another PC keeps them safe.
        </Banner>
      )}
    </>
  )
}

function StartFound({ step, view }: { step: GuideStep; view: GuideView }) {
  const check = view.start_check
  if (!check) {
    return (
      <Banner tone="neutral" title={step.words}>
        {STEP.start.done_when}
      </Banner>
    )
  }
  const found = check.checks.filter((one) => one.mark.light === 'bad' || one.mark.light === 'warn')
  const [tone, title] = !step.is_done
    ? (['bad', 'Mirroring cannot start yet'] as const)
    : check.can_start
      ? (['ok', 'Everything is ready'] as const)
      : // It runs already, so a red line of the check does not take the step back.
        (['warning', step.words] as const)
  const clients = check.checks.find((one) => one.about === 'clients')?.mark.words
  return (
    <Banner tone={tone} title={title}>
      {found.length === 0 ? (
        `${clients}. The check before the start found no problem.`
      ) : (
        <ul className="list-disc pl-5">
          {found.map((one) => (
            <li key={one.about}>
              {one.title}: {one.mark.words}
            </li>
          ))}
        </ul>
      )}
    </Banner>
  )
}

function StepPanel({ step, view }: { step: GuideStep; view: GuideView }) {
  const words = STEP[step.id]
  const at = view.steps.indexOf(step)
  const [before, after] = [view.steps[at - 1], view.steps[at + 1]]
  const lines = step.id === 'start' && view.report_at ? [...words.points.lines, `The report of each day comes at ${view.report_at} IST, on the page Reports.`] : words.points.lines
  return (
    <Panel aria-label={words.title} className="flex flex-col gap-3.5 px-5 py-[18px]">
      <div>
        <div className="text-2xs text-muted-foreground">
          Step {at + 1} of {view.steps.length}
        </div>
        <h2 className="text-base font-semibold">{words.title}</h2>
        <p className="mt-0.5 text-muted-foreground">{words.about}</p>
      </div>
      <div>
        <h3 className="font-medium">{words.points.title}</h3>
        <ul className="mt-1 flex list-disc flex-col gap-1 pl-5">
          {lines.map((line) => (
            <li key={line}>{line}</li>
          ))}
        </ul>
      </div>
      <Found step={step} view={view} />
      <div className="flex flex-wrap gap-2">
        <Open step={step} nextOpen={nextStep(view.steps) === step || step.can_be_left_out} />
      </div>
      <div className="flex flex-wrap items-center justify-between gap-2 border-t pt-3.5">
        {before ? (
          <AppButton kind="quiet" nativeButton={false} render={<Link to="/guide" search={{ step: before.id }} />}>
            Back
          </AppButton>
        ) : (
          <span />
        )}
        {after ? (
          <AppButton kind={step.is_done ? 'primary' : 'outline'} nativeButton={false} render={<Link to="/guide" search={{ step: after.id }} />}>
            Next: {STEP[after.id].name}
          </AppButton>
        ) : (
          <p className="text-2xs text-muted-foreground">You find the guide again under Settings, This PC and version.</p>
        )}
      </div>
    </Panel>
  )
}

export function GuidePage() {
  const { step: asked } = useSearch({ from: '/guide' })
  const may = useMe().may.includes('change_settings')
  const { data: view, error, refetch } = useQuery(guideQuery(may))
  const step = view && (view.steps.find((one) => one.id === asked) ?? nextStep(view.steps))
  const about = !view ? 'What the app needs before it can start in TEST.' : `${progressWords(view.steps)}.${view.is_set_up ? '' : ' You can leave at any time; the guide goes on where you were.'}`
  return (
    <>
      <PageHead title="Set-up guide" about={about}>
        {view && !view.is_set_up && (
          <AppButton kind="quiet" nativeButton={false} render={<Link to="/" />} onClick={stopFollowing}>
            Do this later
          </AppButton>
        )}
      </PageHead>
      {!may && (
        <Panel>
          <Nothing>A person with the right “Everything” sets the app up.</Nothing>
        </Panel>
      )}
      {!view && <Refusal error={error} title="The guide could not be read" onRetry={() => void refetch()} />}
      {may && !view && !error && <Loading rows={8} />}
      {view && step && (
        <div className="flex flex-wrap items-start gap-3">
          <div className="min-w-0 flex-[2_1_340px]">
            <TitledPanel title="Steps" about="A step is done when the app has checked it">
              <StepList steps={view.steps} shown={step.id} />
            </TitledPanel>
          </div>
          <div className="min-w-0 flex-[3.35_1_440px]">
            <StepPanel key={step.id} step={step} view={view} />
          </div>
        </div>
      )}
    </>
  )
}
