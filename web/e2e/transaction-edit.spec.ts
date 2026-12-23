// Editing a transaction's payee, memo, tags and exclusion (docs/spec/m3-categorization-review.md
// #transactions-editing-arrives) on rows of its own, imported from an old fake file, then the
// Imported, uncategorized and Auto-categorized filters. It runs last, so no other spec sees its
// rows.
import { expect, test } from '@playwright/test'

test.use({ locale: 'en-US' })

const file = {
  name: 'old-bank.csv',
  mimeType: 'text/csv',
  buffer: Buffer.from(
    'Date,Description,Amount\n2020-03-01,DEMO OLD BAKERY,-7.25\n2020-03-08,DEMO OLD BAKERY,-8.50\n',
  ),
}

test('each detail is edited and kept, and the two new filters list their rows', async ({
  page,
}) => {
  await page.goto('/accounts')
  await page.getByRole('button', { name: 'New account' }).click()
  const account = page.getByRole('form', { name: 'New account' })
  await account.getByLabel('Name').fill('Fake edit account')
  await account.getByLabel("What's in it today?").fill('100')
  await account.getByRole('button', { name: 'Create account' }).click()
  await expect(account).toBeHidden()

  const importFile = async (added: string) => {
    await page.goto('/import/file')
    await page.getByLabel('Account').selectOption({ label: 'Fake edit account' })
    await page.getByLabel('Bank file').setInputFiles(file)
    const mapping = page.getByRole('region', { name: 'Mapping' })
    const preview = page.getByRole('region', { name: 'Preview' })
    await expect(mapping.or(preview)).toBeVisible()
    if (await mapping.isVisible()) {
      await mapping.getByRole('button', { name: 'Preview' }).click()
    }
    await preview.getByRole('button', { name: 'Import' }).click()
    await expect(
      page.getByRole('region', { name: 'Imported' }).getByTestId('done-summary'),
    ).toContainText(added)
  }
  await importFile('2 added')

  // Both rows are old and uncategorized: listed, and nothing was categorized by the app.
  await page.goto('/transactions?q=Old+Bakery')
  const rows = page.getByRole('table', { name: 'Transactions' }).locator('tbody tr')
  await expect(rows).toHaveCount(2)
  await page.getByRole('button', { name: 'Imported, uncategorized' }).click()
  await expect(page).toHaveURL(/imported_uncategorized=true/)
  await expect(rows).toHaveCount(2)
  await page.getByRole('button', { name: 'Auto-categorized' }).click()
  await expect(page.getByText('No transactions match.')).toBeVisible()
  await page.getByRole('button', { name: 'Auto-categorized' }).click()

  // Edit the older row.
  await rows.last().getByRole('link').click()
  const detail = page.getByRole('complementary')
  const form = detail.getByRole('form', { name: 'Changes' })
  await form.getByLabel('Payee').fill('My Old Bakery')
  await form.getByLabel('Memo').fill('birthday cake')
  await form.getByLabel('Tags').fill('party, treat')
  await form.getByLabel('Exclude from budgets').check()
  await form.getByRole('button', { name: 'Save' }).click()
  // The details below follow once it's saved and read back.
  const shown = detail.getByRole('definition')
  await expect(shown.filter({ hasText: 'birthday cake' })).toBeVisible()
  await expect(shown.filter({ hasText: 'Excluded' })).toBeVisible()

  // Kept on reload, this row only, and through the same file again.
  await importFile('0 added')
  await page.goto('/transactions?q=Old+Bakery')
  await expect(rows.filter({ hasText: 'My Old Bakery' })).toHaveCount(1)
  await expect(rows).toHaveCount(2)
  await rows.filter({ hasText: 'My Old Bakery' }).getByRole('link').click()
  await expect(form.getByLabel('Payee')).toHaveValue('My Old Bakery')
  await expect(form.getByLabel('Memo')).toHaveValue('birthday cake')
  await expect(form.getByLabel('Tags')).toHaveValue('party treat')
  await expect(form.getByLabel('Exclude from budgets')).toBeChecked()

  // A category takes the row out of Imported, uncategorized.
  await form.getByLabel('Category', { exact: true }).selectOption({ index: 1 })
  await form.getByRole('button', { name: 'Save' }).click()
  await expect(shown.filter({ hasText: 'Set by' })).toBeVisible()
  await page.goto('/transactions?q=Old+Bakery&imported_uncategorized=true')
  await expect(rows).toHaveCount(1)
  await expect(rows).not.toContainText('My Old Bakery')
})
