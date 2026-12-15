import { render, screen, within } from '@testing-library/react'
import { describe, expect, it } from 'vitest'
import type { BackgroundCommand } from '../hooks/use-mux-api'
import { tFor } from '../i18n/i18n-context'
import {
  BackgroundTaskList,
  backgroundTasks,
  taskDuration,
  taskFacts,
} from './background-tasks'
import { SubagentTree, subagentSummary } from './subagent-tree'

const en = tFor('en')
const NOW = Date.parse('2026-12-15T10:00:00Z')

const build: BackgroundCommand = {
  id: 'b1',
  title: 'Build exe, commit and push',
  kind: 'shell',
  startTs: '2026-12-15T09:57:00Z',
}
const watch: BackgroundCommand = {
  id: 'm1',
  title: 'Watch the deploy',
  kind: 'monitor',
  startTs: '2026-12-15T09:59:30Z',
}
const failed: BackgroundCommand = {
  id: 'b0',
  title: 'cargo test',
  kind: 'shell',
  startTs: '2026-12-15T09:40:00Z',
  status: 'error',
  endTs: '2026-12-15T09:42:05Z',
}
const stopped: BackgroundCommand = {
  id: 'b9',
  title: '',
  kind: 'shell',
  startTs: '2026-12-15T09:30:00Z',
  status: 'stopped',
}

describe('backgroundTasks', () => {
  it('lists the running ones, then the ended ones not also running', () => {
    const tasks = backgroundTasks({
      nodes: [],
      commands: [build, watch],
      ended: [failed, { ...build, status: 'done' }],
    })
    expect(tasks.running.map((c) => c.id)).toEqual(['b1', 'm1'])
    expect(tasks.ended.map((c) => c.id)).toEqual(['b0'])
  })

  it('is empty for a tree without commands or no tree', () => {
    expect(backgroundTasks({ nodes: [] })).toEqual({ running: [], ended: [] })
    expect(backgroundTasks(undefined)).toEqual({ running: [], ended: [] })
  })
})

describe('taskFacts', () => {
  it('says the kind, the status and how long, live while running', () => {
    expect(taskFacts(build, NOW, en)).toBe('shell · running · 3 min')
    expect(taskFacts(watch, NOW, en)).toBe('monitor · running · 30 s')
    expect(taskFacts(failed, NOW, en)).toBe('shell · failed · 2 min')
  })

  it('leaves the time out of an ended one without an end time', () => {
    expect(taskDuration(stopped, NOW, en)).toBeUndefined()
    expect(taskFacts(stopped, NOW, en)).toBe('shell · stopped')
  })
})

describe('BackgroundTaskList', () => {
  it('draws nothing when there is nothing to list', () => {
    const { container } = render(<BackgroundTaskList running={[]} now={NOW} />)
    expect(container).toBeEmptyDOMElement()
  })

  it('lists running ones before ended ones, with a title for an untitled one', () => {
    render(
      <BackgroundTaskList
        running={[build]}
        ended={[failed, stopped]}
        now={NOW}
      />,
    )
    const rows = within(
      screen.getByRole('list', { name: 'Background tasks' }),
    ).getAllByRole('listitem')
    expect(rows.map((r) => r.dataset.status)).toEqual([
      'running',
      'error',
      'stopped',
    ])
    expect(rows[0]).toHaveTextContent('Build exe, commit and push')
    expect(rows[2]).toHaveTextContent('Background command')
  })
})

describe('SubagentTree with background commands', () => {
  it('lists the commands under the subagents', () => {
    render(
      <SubagentTree
        tree={{
          nodes: [
            {
              id: 'a1',
              type: 'Explore',
              status: 'running',
              depth: 1,
              children: [],
            },
          ],
          commands: [build],
        }}
        error={false}
        now={NOW}
      />,
    )
    expect(screen.getByRole('list', { name: 'Subagents' })).toBeInTheDocument()
    expect(
      screen.getByRole('list', { name: 'Background tasks' }),
    ).toHaveTextContent('Build exe, commit and push')
  })

  it('lists only the commands when no subagent ran', () => {
    render(
      <SubagentTree
        tree={{ nodes: [], ended: [failed] }}
        error={false}
        now={NOW}
      />,
    )
    expect(screen.queryByText('No subagents.')).not.toBeInTheDocument()
    expect(screen.getByRole('list', { name: 'Background tasks' })).toBeVisible()
  })

  it('counts the running commands in the summary', () => {
    expect(subagentSummary({ nodes: [], commands: [build, watch] }, en)).toBe(
      '2 background tasks running',
    )
    expect(
      subagentSummary(
        {
          nodes: [
            {
              id: 'a1',
              type: 'Explore',
              status: 'done',
              depth: 1,
              children: [],
            },
          ],
          commands: [build],
        },
        en,
      ),
    ).toBe('1 subagent · 1 background task running')
    expect(subagentSummary({ nodes: [], ended: [failed] }, en)).toBeUndefined()
  })
})
