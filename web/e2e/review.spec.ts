// The Review inbox and its badge (docs/spec/m3-categorization-review.md#review), on rows of its
// own. Other specs leave rows waiting too, so the count is compared, not fixed.
import { expect, test, type Page } from '@playwright/test'

test.use({ locale: 'en-US' })

const counted = async (page: Page) =>
  ((await (await page.request.get('/api/v1/review/count')).json()) as { count: number }).count

/** The badge in navigation `name` says `count` wait, or isn't there for none. */
async function expectBadge(page: Page, name: string, count: number) {
  const link = page.getByRole('navigation', { name }).getByRole('link', { name: 'Review' })
  if (count === 0) await expect(link).not.toContainText('waiting')
  else await expect(link.getByText(`${String(count)} waiting`, { exact: true })).toBeAttached()
}

test('the badge counts the waiting rows and follows a pick', async ({ page }) => {
  await page.goto('/accounts')
  await page.getByRole('button', { name: 'New account' }).click()
  const account = page.getByRole('form', { name: 'New account' })
  await account.getByLabel('Name').fill('Fake review account')
  await account.getByLabel("What's in it today?").fill('100')
  await account.getByRole('button', { name: 'Create account' }).click()
  await expect(account).toBeHidden()
  const before = await counted(page)
  await expectBadge(page, 'Sidebar', before)

  await page.goto('/import/file')
  await page.getByLabel('Account').selectOption({ label: 'Fake review account' })
  await page.getByLabel('Bank file').setInputFiles({
    name: 'review.csv',
    mimeType: 'text/csv',
    buffer: Buffer.from(
      'Date,Description,Amount\n2026-11-03,DEMO REVIEW BOOKS,-14.00\n2026-11-10,DEMO REVIEW TOYS,-22.50\n',
    ),
  })
  const mapping = page.getByRole('region', { name: 'Mapping' })
  const preview = page.getByRole('region', { name: 'Preview' })
  await expect(mapping.or(preview)).toBeVisible()
  if (await mapping.isVisible()) await mapping.getByRole('button', { name: 'Preview' }).click()
  await preview.getByRole('button', { name: 'Import' }).click()
  await expect(page.getByRole('region', { name: 'Imported' })).toBeVisible()
  await expectBadge(page, 'Sidebar', before + 2)

  await page
    .getByRole('navigation', { name: 'Sidebar' })
    .getByRole('link', { name: 'Review' })
    .click()
  const waiting = page.getByRole('list', { name: 'Waiting for review' }).getByRole('listitem')
  const more = page.getByRole('button', { name: 'Load more' })
  while (await more.isVisible()) {
    await more.click()
    await page.waitForLoadState('networkidle')
  }
  await expect(waiting).toHaveCount(before + 2)
  const books = waiting.filter({ hasText: 'Demo Review Books' })
  await expect(books).toContainText('new payee')

  // A category takes it out of Review, and off the badge without a reload.
  await books.getByRole('link').click()
  const form = page.getByRole('form', { name: 'Changes' })
  await form.getByLabel('Category', { exact: true }).selectOption({ index: 1 })
  await form.getByRole('button', { name: 'Save' }).click()
  await expect(page.getByLabel('Details')).toContainText('Set by')
  await expectBadge(page, 'Sidebar', before + 1)

  await page.setViewportSize({ width: 412, height: 839 })
  await page.goto('/review')
  await expectBadge(page, 'Tabs', before + 1)
  await expect(waiting.filter({ hasText: 'Demo Review Books' })).toHaveCount(0)
})
