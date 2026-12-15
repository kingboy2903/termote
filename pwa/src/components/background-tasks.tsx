import type { BackgroundCommand, Subagents } from '../hooks/use-mux-api'
import { useT } from '../i18n/i18n-context'
import type { MessageKey } from '../i18n/messages/en'
import type { Translate } from '../i18n/translate'
import { visibleUnsafe } from '../utils/unsafe-chars'
import { SUBAGENT_STATUS, SubagentStatusIcon } from './subagent-tree'

// The background commands of a Claude session (a Bash call run in the
// background, a Monitor, a Workflow), beside its subagents in the trackers
// that list them (the Overview's agent card, the Chat's subagents strip):
// the running ones, then the last to end. The server reads them from the
// transcript with the subagents (Subagents.commands and .ended).

const KIND: Record<BackgroundCommand['kind'], MessageKey> = {
  shell: 'chat.running.shell',
  monitor: 'chat.running.monitor',
  workflow: 'chat.running.workflow',
}

// The commands a tree lists, running first: each once (the server sends an
// id in one list only, but a stale read could name it in both)
export function backgroundTasks(tree: Subagents | undefined) {
  const running = tree?.commands ?? []
  const seen = new Set(running.map((c) => c.id))
  const ended = (tree?.ended ?? []).filter((c) => !seen.has(c.id))
  return { running, ended }
}

// How long a command ran, or has been running, in the subagents' words
export function taskDuration(
  c: BackgroundCommand,
  now: number,
  t: Translate<MessageKey>,
): string | undefined {
  const start = c.startTs ? Date.parse(c.startTs) : Number.NaN
  const end = c.endTs ? Date.parse(c.endTs) : c.status ? Number.NaN : now
  if (!Number.isFinite(start) || !Number.isFinite(end)) return undefined
  const s = Math.max(0, Math.round((end - start) / 1000))
  if (s < 60) return t('chat.subagent.seconds', { n: s })
  if (s < 3600) return t('chat.subagent.minutes', { n: Math.floor(s / 60) })
  return t('chat.subagent.hours', { n: Math.floor(s / 3600) })
}

// "shell · running · 3 min"
export function taskFacts(
  c: BackgroundCommand,
  now: number,
  t: Translate<MessageKey>,
): string {
  const status = c.status ?? 'running'
  return [
    t(KIND[c.kind] ?? KIND.shell),
    t(SUBAGENT_STATUS[status].word),
    taskDuration(c, now, t),
  ]
    .filter(Boolean)
    .join(' · ')
}

interface Props {
  running: readonly BackgroundCommand[]
  ended?: readonly BackgroundCommand[]
  // Server time (ms)
  now: number
}

// The list, under its own heading; nothing when there is nothing to list
export function BackgroundTaskList({ running, ended = [], now }: Props) {
  const { t } = useT()
  if (!running.length && !ended.length) return null
  const rows = [...running, ...ended]
  return (
    <div className="flex flex-col gap-1">
      <h4 className="text-[12px] text-fg-muted">{t('chat.tasks.list')}</h4>
      <ul aria-label={t('chat.tasks.list')} className="flex flex-col gap-1">
        {rows.map((c) => {
          const status = c.status ?? 'running'
          return (
            <li
              key={c.id}
              data-status={status}
              className="flex min-w-0 items-start gap-1.5 border-l border-border pl-2 text-[12px]"
            >
              <SubagentStatusIcon status={status} size={13} />
              <span className="flex min-w-0 flex-col">
                <span className="truncate text-fg">
                  {visibleUnsafe(c.title) || t('chat.running.untitled')}
                </span>
                <span className="truncate text-fg-muted tabular-nums">
                  {taskFacts(c, now, t)}
                </span>
              </span>
            </li>
          )
        })}
      </ul>
    </div>
  )
}
