import { useCallback, useEffect, useState } from 'react'
import {
  fetchPlanLimits,
  type PlanLimitsStatus,
  setPlanLimitsStatusline,
} from '../hooks/use-mux-api'
import { useT } from '../i18n/i18n-context'
import { formatAgo } from '../utils/format-ago'
import { planLimitsDocsUrl, planLimitsErrorText } from '../utils/plan-limits'
import { visibleUnsafe } from '../utils/unsafe-chars'
import { Button } from './ui/button'
import { ConfirmDialog } from './ui/confirm-dialog'
import { Switch } from './ui/switch'

// Settings → Usage → Plan limits, the server's part: Claude Code's status
// line as the source of Claude's limits (asked through a dialog naming the
// settings.json changed). A pane's own Claude config dir gets it only when
// confirmed here, as Claude Code questions does. Only a full device changes
// it, and only a signed-in browser turns it on; a view-only one sees it as
// it is. machine: the label of the machine open, whose plan limits these
// are ('' or absent for this server).
export function PlanLimitsSection({ machine }: { machine?: string } = {}) {
  const { t, locale } = useT()
  const [status, setStatus] = useState<PlanLimitsStatus | null>(null)
  const [asking, setAsking] = useState(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [notes, setNotes] = useState<string[]>([])

  const load = useCallback(() => {
    fetchPlanLimits()
      .then(setStatus)
      .catch(() => setStatus(null))
  }, [])
  useEffect(() => load(), [load])

  // On: the default dir and the pane dirs named; off: every dir.
  const setStatusline = async (on: boolean, dirs: string[] = []) => {
    setBusy(true)
    setError(null)
    setNotes([])
    try {
      const results = await setPlanLimitsStatusline(on, dirs)
      setNotes(
        results
          .filter((r) => r.outcome === 'changed')
          .map((r) =>
            t('settings.planLimitsStatusline.changed', {
              name: visibleUnsafe(r.name ?? ''),
            }),
          ),
      )
    } catch (err) {
      setError(planLimitsErrorText(err, t))
    } finally {
      setBusy(false)
      load()
    }
  }

  if (!status) return null
  const full = status.full
  // A full client that is not a signed-in browser turns it off only.
  const offOnly = !full && !!status.browserOnly
  const machineName = machine ? visibleUnsafe(machine) : ''
  const statusline = status.statusline
  const statuslineOn = statusline.installed.length > 0
  const reason = statusline.reason
  // Where turning it on writes: the default Claude config dir
  const defaultDir = statusline.default?.name
  const pending = statuslineOn ? (statusline.pendingDirs ?? []) : []
  const lastAt = statusline.lastAt ? Date.parse(statusline.lastAt) : Number.NaN
  return (
    <div className="flex flex-col gap-3 px-4 py-2.5 ui-native:bg-surface-raised">
      {machineName && (
        <p
          className="m-0 text-[12px] text-fg-muted"
          data-testid="plan-limits-machine"
        >
          {t('settings.planLimitsMachine', { machine: machineName })}
        </p>
      )}
      <div className="flex items-center gap-3">
        <div className="min-w-0 flex-1">
          <p className="m-0 text-[15px] text-fg ui-terminal:font-label ui-terminal:text-[13px]">
            {t('settings.planLimitsStatusline')}
          </p>
          <p className="m-0 text-[12px] text-fg-muted">
            {reason
              ? t(`settings.planLimitsStatusline.${reason}`)
              : t('settings.planLimitsStatuslineDesc')}
            {!full &&
              ` ${t(
                offOnly
                  ? machineName
                    ? 'settings.planLimitsSignInOnlyMachine'
                    : 'settings.planLimitsSignInOnly'
                  : machineName
                    ? 'settings.planLimitsFullOnlyMachine'
                    : 'settings.planLimitsFullOnly',
              )}`}
            {statuslineOn &&
              Number.isFinite(lastAt) &&
              ` ${t('settings.planLimitsStatusline.lastAt', {
                ago: formatAgo(Math.max(0, Date.now() - lastAt), t),
              })}`}
          </p>
        </div>
        <Switch
          label={t('settings.planLimitsStatusline')}
          checked={statuslineOn}
          disabled={
            busy ||
            (!statusline.available && !statuslineOn) ||
            (!full && !(offOnly && statuslineOn))
          }
          onChange={(on) => (on ? setAsking(true) : void setStatusline(false))}
        />
      </div>
      {full &&
        pending.map((d) => (
          <div
            key={d.key}
            data-testid="plan-limits-pending"
            className="flex items-center gap-3"
          >
            <p className="m-0 min-w-0 flex-1 break-words text-[12px] text-fg-muted">
              {d.name
                ? t('settings.planLimitsStatusline.pending', {
                    dir: visibleUnsafe(d.name),
                  })
                : t('settings.planLimitsStatusline.pendingAnon')}
            </p>
            <Button
              variant="secondary"
              size="sm"
              disabled={busy}
              onClick={() => void setStatusline(true, [d.key])}
            >
              {t('settings.planLimitsStatusline.confirmDir')}
            </Button>
          </div>
        ))}
      {error && (
        <p role="alert" className="m-0 text-sm text-danger">
          {error}
        </p>
      )}
      {notes.map((n) => (
        <p key={n} role="status" className="m-0 text-sm text-fg-muted">
          {n}
        </p>
      ))}
      <a
        href={planLimitsDocsUrl(locale)}
        target="_blank"
        rel="noreferrer"
        className="self-start text-[12px] text-accent underline-offset-2 hover:underline"
      >
        {t('settings.planLimitsDocs')}
      </a>
      <ConfirmDialog
        isOpen={asking}
        title={t('settings.planLimitsStatuslineConfirm.title')}
        confirmLabel={t('settings.planLimitsStatuslineConfirm.confirm')}
        onCancel={() => setAsking(false)}
        onConfirm={() => {
          setAsking(false)
          void setStatusline(true)
        }}
      >
        {t('settings.planLimitsStatuslineConfirm.body', {
          dirs: defaultDir ? visibleUnsafe(defaultDir) : '~/.claude',
        })}
        {machineName &&
          ` ${t('settings.planLimitsStatuslineConfirm.machine', { machine: machineName })}`}
      </ConfirmDialog>
    </div>
  )
}
