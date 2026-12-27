// The Review inbox, one card at a time, and its badge (docs/spec/m3-categorization-review.md#review),
// on rows of its own. Other specs leave rows waiting too, so those are categorized first.
import { expect, test, type Page } from '@playwright/test'
import { smallTargets } from './look.js'
import { ago, onlyWaiting } from './review-rows.js'

test.use({ locale: 'en-US' })

/** The same day as the card says it. */
const said = (days: number) =>
  new Date(`${ago(days)}T00:00:00Z`).toLocaleDateString('en-US', {
    dateStyle: 'medium',
    timeZone: 'UTC',
  })

/** The badge in navigation `name` says `count` wait, or isn't there for none. */
async function expectBadge(page: Page, name: string, count: number) {
  const link = page.getByRole('navigation', { name }).getByRole('link', { name: 'Review' })
  if (count === 0) await expect(link).not.toContainText('waiting')
  else await expect(link.getByText(`${String(count)} waiting`, { exact: true })).toBeAttached()
}

test('five rows are worked through on a phone and one on a desktop', async ({ page }) => {
  await onlyWaiting(page, 'Fake review account', [
    `${ago(9)},DEMO REVIEW BOOKS,-14.00`,
    `${ago(8)},DEMO REVIEW BOOKS,-9.25`,
    `${ago(7)},DEMO REVIEW TOYS,-22.50`,
    `${ago(6)},DEMO REVIEW BOOKS,-31.00`,
    `${ago(5)},DEMO REVIEW CAFE,-4.75`,
    `${ago(4)},DEMO REVIEW TOYS,-18.00`,
  ])
  await expectBadge(page, 'Sidebar', 6)

  const card = page.getByRole('article')
  const payee = card.getByRole('heading')
  const other = card.getByRole('button', { name: 'Other category' })
  const suggestions = card.getByRole('button', { name: /confidence/ })
  const sheet = page.getByRole('dialog', { name: 'Choose a category' })
  const search = sheet.getByRole('combobox', { name: 'Search categories' })
  const options = sheet.getByRole('option')

  await page.setViewportSize({ width: 412, height: 839 })
  await page.goto('/review')
  await expect(payee).toHaveText('Demo Review Books')
  await expect(card).toContainText('DEMO REVIEW BOOKS')
  await expect(card).toContainText(`${said(9)} · Fake review account`)
  await expect(card).toContainText('−€14.00')
  await expect(card).toContainText('new payee')
  // No history, so nothing or the classifier's guesses, once it has trained on this install.
  expect([0, 2, 3]).toContain(await suggestions.count())
  expect(await smallTargets(page)).toEqual([])

  // The keyboard alone: open, search, change its mind, search again and pick.
  await other.focus()
  await page.keyboard.press('Enter')
  await expect(search).toBeFocused()
  await expect(options.first()).toBeVisible()
  const names = await options.allInnerTexts()
  const [first, second] = names
  if (first === undefined || second === undefined) throw new Error('two categories are needed')
  expect(await smallTargets(page)).toEqual([])
  await page.keyboard.type('zzz')
  await expect(sheet.getByText('Nothing matches.')).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(sheet).toBeHidden()
  await expect(other).toBeFocused()
  await page.keyboard.press('Enter')
  await expect(search).toBeFocused()
  await expect(options).toHaveCount(names.length)
  await page.keyboard.type(first)
  await expect(options.first()).toHaveText(first)
  await page.keyboard.press('Enter')

  // The next card has the focus, and what was just picked is its suggestion.
  await expect(card).toContainText(said(8))
  await expect(payee).toBeFocused()
  await expect(suggestions).toHaveCount(1)
  await expect(suggestions).toContainText(first)
  await expect(suggestions).toContainText('100% confidence')
  await expectBadge(page, 'Tabs', 5)
  await suggestions.click()

  // The first is highlighted from the start; an arrow moves to the second.
  await expect(payee).toHaveText('Demo Review Toys')
  await other.click()
  await expect(search).toBeFocused()
  await expect(options.first()).toHaveAttribute('data-highlighted', '')
  await page.keyboard.press('ArrowDown')
  await expect(options.nth(1)).toHaveAttribute('data-highlighted', '')
  await page.keyboard.press('Enter')

  await expect(card).toContainText(said(6))
  await suggestions.click()
  await expect(payee).toHaveText('Demo Review Cafe')
  await other.click()
  await options.first().click()
  await expect(card).toContainText(said(4))
  await expectBadge(page, 'Tabs', 1)

  // A desktop centres the card in what the sidebar leaves.
  await page.setViewportSize({ width: 1280, height: 720 })
  const main = await page.getByRole('main').boundingBox()
  const box = await card.boundingBox()
  if (main === null || box === null) throw new Error('no card')
  expect(Math.abs(main.x + main.width / 2 - (box.x + box.width / 2))).toBeLessThan(2)
  await other.click()
  await search.fill(second)
  await expect(options.first()).toHaveText(second)
  await page.keyboard.press('Enter')
  await expect(page.getByText('Nothing to review.')).toBeVisible()
  await expectBadge(page, 'Sidebar', 0)

  // Each is the person's own choice.
  await page.goto('/transactions?q=Demo+Review+Cafe')
  await page.getByRole('main').getByText('Demo Review Cafe').locator('visible=true').first().click()
  await expect(page.getByLabel('Details')).toContainText('Set by')
})
