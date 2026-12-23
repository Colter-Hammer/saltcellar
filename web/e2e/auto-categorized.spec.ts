// Rows the pipeline categorized from payee history (docs/spec/m3-categorization-review.md#7-decide):
// the Auto-categorized filter lists them, and each detail says why. On rows of its own.
import { expect, test } from '@playwright/test'

test.use({ locale: 'en-US' })

const bankFile = (name: string, rows: string) => ({
  name,
  mimeType: 'text/csv',
  buffer: Buffer.from(`Date,Description,Amount\n${rows}\n`),
})

test('an auto-categorized row is filtered and says why', async ({ page }) => {
  await page.goto('/accounts')
  await page.getByRole('button', { name: 'New account' }).click()
  const account = page.getByRole('form', { name: 'New account' })
  await account.getByLabel('Name').fill('Fake habit account')
  await account.getByLabel("What's in it today?").fill('100')
  await account.getByRole('button', { name: 'Create account' }).click()
  await expect(account).toBeHidden()

  const importFile = async (file: ReturnType<typeof bankFile>) => {
    await page.goto('/import/file')
    await page.getByLabel('Account').selectOption({ label: 'Fake habit account' })
    await page.getByLabel('Bank file').setInputFiles(file)
    const mapping = page.getByRole('region', { name: 'Mapping' })
    const preview = page.getByRole('region', { name: 'Preview' })
    await expect(mapping.or(preview)).toBeVisible()
    if (await mapping.isVisible()) {
      await mapping.getByRole('button', { name: 'Preview' }).click()
    }
    await preview.getByRole('button', { name: 'Import' }).click()
    await expect(page.getByRole('region', { name: 'Imported' })).toBeVisible()
  }
  const rows = page.getByRole('table', { name: 'Transactions' }).locator('tbody tr')
  const detail = page.getByRole('complementary')
  const details = detail.getByLabel('Details')

  // A payee never seen waits, saying so, until a person picks a category.
  await importFile(bankFile('habit-1.csv', '2026-11-02,DEMO HABIT COFFEE,-4.50'))
  await page.goto('/transactions?q=Habit+Coffee')
  await rows.first().getByRole('link').click()
  await expect(details).toContainText('Not categorized')
  await expect(details).toContainText('new payee')
  const form = detail.getByRole('form', { name: 'Changes' })
  const picker = form.getByLabel('Category', { exact: true })
  await picker.selectOption({ index: 1 })
  const category = (await picker.locator('option:checked').textContent())?.trim() ?? ''
  await form.getByRole('button', { name: 'Save' }).click()
  await expect(details).toContainText('Set by')

  // The next one is categorized from that.
  await importFile(bankFile('habit-2.csv', '2026-11-09,DEMO HABIT COFFEE,-4.75'))
  await page.goto('/transactions?q=Habit+Coffee')
  await expect(rows).toHaveCount(2)
  await page.getByRole('button', { name: 'Auto-categorized' }).click()
  await expect(rows).toHaveCount(1)
  await rows.first().getByRole('link').click()
  await expect(details).toContainText(`1 of 1 → ${category}`)
  await expect(details).not.toContainText('Not categorized')
})
