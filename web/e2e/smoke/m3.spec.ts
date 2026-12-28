// Milestone 3's smoke test (docs/spec/m3-categorization-review.md, Done when), the main flow in one
// go on a fresh install of its own: E2E_M3_BASE_URL, with its log through E2E_M3_APP_LOGS. The
// setup wizard, bank files imported into two manual accounts, one transaction reviewed, another
// split, a suggested transfer confirmed, and the next file's row categorized from what Review
// taught. Dates are relative to today, since rows over 90 days old never reach Review.
import { expect, test, type Page } from '@playwright/test'
import { appLog, setupCode } from '../app.js'
import { ago, importRows, newAccount } from '../review-rows.js'

const PASSWORD = 'a smoke test passphrase'

test.use({ locale: 'en-US', timezoneId: 'Europe/Berlin' })
// The whole milestone in one test, three imports and a dozen page loads.
test.setTimeout(90_000)

async function choose(page: Page, label: string, query: string, option: string) {
  const field = page.getByRole('combobox', { name: label })
  await field.click()
  await field.fill(query)
  await page.getByRole('option', { name: option }).click()
  await expect(field).toHaveValue(option)
}

test('import, review, split, confirm a transfer and see the next one categorized', async ({
  page,
}) => {
  // Setup, with the starter categories.
  await page.goto('/')
  await expect(page).toHaveURL(/\/setup$/)
  await page.getByLabel('Setup code').fill(setupCode(appLog('E2E_M3_APP_LOGS')))
  await page.getByRole('button', { name: 'Continue' }).click()
  await choose(page, 'Currency', 'euro', 'Euro (EUR)')
  await page.getByRole('button', { name: 'Continue' }).click()
  await page.getByLabel('Your name').fill('Robin Example')
  await page.getByLabel('Username').fill('robin')
  await page.getByLabel('Password', { exact: true }).fill(PASSWORD)
  await page.getByLabel('Password again').fill(PASSWORD)
  await page.getByRole('button', { name: 'Finish setup' }).click()
  await expect(page).toHaveURL(/\/transactions$/)
  await page.goto('/categories')
  await page.getByRole('button', { name: 'Use starter categories' }).click()
  await expect(page.getByTestId('group-Food')).toBeVisible()

  // Two files. Neither side of the 250.00 says transfer, so the app only suggests it.
  await newAccount(page, 'Fake checking')
  await newAccount(page, 'Fake savings')
  await importRows(page, 'Fake checking', [
    `${ago(10)},DEMO CORNER MARKET,-18.40`,
    `${ago(9)},ZZTOP HARDWARE,-64.00`,
    `${ago(8)},QUIET MOVE OUT,-250.00`,
  ])
  await importRows(page, 'Fake savings', [`${ago(8)},QUIET MOVE IN,250.00`])

  // Review: the oldest first, both new payees. The transfer's sides don't wait here.
  await page.goto('/review')
  const card = page.getByRole('article')
  const payee = card.getByRole('heading')
  const progress = page.getByTestId('review-progress')
  await expect(progress).toHaveText('0 of 2 done')
  await expect(payee).toHaveText('Demo Corner Market')
  await expect(card).toContainText('new payee')
  await card.getByRole('button', { name: 'Other category', exact: true }).click()
  await page.getByRole('option', { name: 'Groceries' }).click()

  // Split the next one.
  await expect(payee).toHaveText('Zztop Hardware')
  await expect(progress).toHaveText('1 of 2 done')
  await card.getByRole('button', { name: 'Split', exact: true }).click()
  const sheet = page.getByRole('dialog', { name: 'Split transaction' })
  await sheet.getByLabel('Line 1 category').selectOption({ label: 'Groceries' })
  await sheet.getByLabel('Line 1 amount').fill('40.00')
  await sheet.getByLabel('Line 2 category').selectOption({ label: 'Household' })
  await sheet.getByRole('button', { name: 'Rest to line 2' }).click()
  await sheet.getByRole('button', { name: 'Save split' }).click()
  await expect(sheet).toBeHidden()
  await expect(card).toHaveCount(0)
  await page.screenshot({ path: 'test-results/smoke-m3-reviewed.png' })

  // Confirm the transfer.
  await page.goto('/transfers')
  const pair = (name: string) =>
    page
      .getByRole('list', { name })
      .getByRole('listitem')
      .filter({ hasText: 'Fake checking →to Fake savings' })
      .filter({ hasText: '250.00' })
  await pair('Transfer candidates').getByRole('button', { name: 'Confirm' }).click()
  await expect(page.getByRole('status').filter({ hasText: 'Transfer confirmed' })).toBeVisible()
  await expect(pair('Transfer candidates')).toHaveCount(0)
  await expect(pair('Recent transfers')).toBeVisible()
  await page.screenshot({ path: 'test-results/smoke-m3-transfer.png' })

  // The next file's row is categorized from the pick above, without Review.
  await importRows(page, 'Fake checking', [`${ago(1)},DEMO CORNER MARKET,-21.15`])
  await page.goto('/transactions?q=Corner+Market')
  const rows = page.getByRole('table', { name: 'Transactions' }).locator('tbody tr')
  await expect(rows).toHaveCount(2)
  await page.getByRole('button', { name: 'Auto-categorized' }).click()
  await expect(rows).toHaveCount(1)
  await expect(rows.first()).toContainText('Groceries')
  await rows.first().getByRole('link').click()
  await expect(page.getByRole('complementary').getByLabel('Details')).toContainText(
    '1 of 1 → Groceries',
  )
  await page.screenshot({ path: 'test-results/smoke-m3-auto.png' })

  // Nothing is left waiting, and the split kept its two lines.
  await page.goto('/review')
  await expect(page.getByText('Nothing to review.')).toBeVisible()
  await page.goto('/transactions?q=Zztop')
  await expect(rows).toHaveCount(1)
  await expect(rows.first()).toContainText('Split · 2 categories')
  await rows.first().getByRole('link').click()
  await page.getByRole('complementary').getByRole('button', { name: 'Edit split' }).click()
  await expect(sheet.getByLabel('Line 1 category').locator('option:checked')).toHaveText(
    'Groceries',
  )
  await expect(sheet.getByLabel('Line 1 amount')).toHaveValue('40.00')
  await expect(sheet.getByLabel('Line 2 category').locator('option:checked')).toHaveText(
    'Household',
  )
  await expect(sheet.getByLabel('Line 2 amount')).toHaveValue('24.00')
})
