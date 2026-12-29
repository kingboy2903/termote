import { expect, type Page, test } from './fixtures'

// Plan limits in the interactive demo (playwright.demo.config.ts): its
// overview carries a Claude account its status line reported and a Codex
// account its transcript recorded, both made up; the plan limits routes
// answer from the demo too, and nothing is ever read.

const errors = new WeakMap<Page, string[]>()

test.beforeEach(async ({ page }) => {
  const list: string[] = []
  errors.set(page, list)
  page.on('console', (msg) => {
    if (msg.type() === 'error') list.push(msg.text())
  })
  page.on('pageerror', (err) => list.push(err.message))
})

test.afterEach(async ({ page }) => {
  expect(errors.get(page), 'console errors').toEqual([])
})

async function open(page: Page) {
  await page.goto('./')
  await expect(page.getByText('Demo with fake data')).toBeVisible()
}

const chip = (page: Page) => page.getByTestId('plan-limits-chip')
const popover = (page: Page) => page.getByRole('dialog', { name: 'Plan limits' })

async function openPlanLimitsSettings(page: Page) {
  await page.getByRole('button', { name: 'More' }).click()
  await page.getByRole('menuitem', { name: 'Settings' }).click()
  await page
    .getByRole('navigation', { name: 'Settings groups' })
    .getByRole('button', { name: 'Usage' })
    .click()
}

test.describe('plan limits on a desktop', () => {
  test.use({ viewport: { width: 1280, height: 800 } })

  test('the sidebar footer shows each agent and opens every account', async ({ page }) => {
    await open(page)
    await expect(page.getByTestId('sidebar-footer')).toBeVisible()
    await expect(chip(page)).toHaveAccessibleName(
      'Plan limits: Claude Code Weekly 42% used, Codex Weekly 33% used',
    )
    await chip(page).click()
    await expect(popover(page)).toContainText('Weekly · Opus')
    await expect(popover(page)).toContainText('from the status line')
    await expect(popover(page)).toContainText('resets in')
    await page.keyboard.press('Escape')
    await expect(popover(page)).toBeHidden()
    await expect(chip(page)).toBeFocused()
  })

  test('Settings switch the window, used or left, and off', async ({ page }) => {
    await open(page)
    await openPlanLimitsSettings(page)
    await page.getByRole('radiogroup', { name: 'Limit in the sidebar' }).getByRole('radio', { name: 'Session' }).click()
    await page.getByRole('radiogroup', { name: 'Plan limits' }).getByRole('radio', { name: 'Remaining' }).click()
    await page.keyboard.press('Escape')
    await expect(chip(page)).toHaveAccessibleName(
      'Plan limits: Claude Code Session 83% left, Codex Session 88% left',
    )
    await openPlanLimitsSettings(page)
    await page.getByRole('radiogroup', { name: 'Plan limits' }).getByRole('radio', { name: 'Off' }).click()
    await page.keyboard.press('Escape')
    await expect(chip(page)).toHaveCount(0)
  })

  test('the status line is the only source to turn on, and no sign-in is read', async ({ page }) => {
    await open(page)
    await openPlanLimitsSettings(page)
    await expect(page.getByRole('switch', { name: 'Read the sign-ins for plan limits' })).toHaveCount(0)
    await expect(page.getByRole('switch', { name: "Read Claude's limits from its status line" })).toBeChecked()
    await expect(page.getByRole('link', { name: 'Where the limits come from' })).toBeVisible()
  })

  test('the collapsed sidebar keeps an icon that opens them', async ({ page }) => {
    await open(page)
    await page.getByRole('button', { name: 'Collapse sidebar' }).click()
    await expect(chip(page)).toBeVisible()
    await chip(page).click()
    await expect(popover(page)).toContainText('Codex')
  })
})

test.describe('plan limits on a phone', () => {
  test.use({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true })

  test('sit behind the header status button, inside the screen', async ({ page }) => {
    await open(page)
    // One button for the host, the pane's usage and the plan limits
    await expect(chip(page)).toHaveCount(0)
    const button = page.getByTestId('header-status-menu')
    await expect(button).toBeVisible()
    await button.click()
    const pop = page.getByRole('dialog', { name: 'Status' })
    await expect(pop).toContainText('Weekly · Opus')
    const box = await pop.boundingBox()
    expect(box?.x).toBeGreaterThanOrEqual(0)
    expect((box?.x ?? 0) + (box?.width ?? 0)).toBeLessThanOrEqual(390)
    await page.keyboard.press('Escape')
    await expect(pop).toBeHidden()
    await expect(button).toBeFocused()
  })
})
