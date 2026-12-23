// The split sheet (docs/spec/m3-categorization-review.md#review): a transaction split three ways on
// a phone, then on a desktop, on manual rows of its own. It runs last, so no other spec sees them.
import { expect, test } from '@playwright/test'
import { smallTargets } from './look.js'

test.use({ locale: 'en-US' })

test('a transaction is split three ways on a phone and on a desktop', async ({ page }) => {
  await page.goto('/accounts')
  await page.getByRole('button', { name: 'New account' }).click()
  const account = page.getByRole('form', { name: 'New account' })
  await account.getByLabel('Name').fill('Fake split account')
  await account.getByLabel("What's in it today?").fill('100')
  await account.getByRole('button', { name: 'Create account' }).click()
  await expect(account).toBeHidden()

  const detail = page.getByRole('complementary')
  const changes = detail.getByRole('form', { name: 'Changes' })
  const sheet = page.getByRole('dialog', { name: 'Split transaction' })
  const save = sheet.getByRole('button', { name: 'Save split' })
  const remaining = sheet.getByTestId('split-remaining')
  const lines = detail.getByRole('list', { name: 'Split lines' }).getByRole('listitem')

  for (const [payee, size] of [
    ['Fake Phone Store', { width: 412, height: 839 }],
    ['Fake Desk Store', { width: 1280, height: 720 }],
  ] as const) {
    await page.setViewportSize(size)
    await page.goto('/transactions')
    await page.getByRole('button', { name: 'New transaction' }).click()
    const entry = page.getByRole('form', { name: 'New transaction' })
    await entry.getByLabel('Account').selectOption({ label: 'Fake split account' })
    await entry.getByLabel('Amount').fill('10.00')
    await entry.getByLabel('Payee').fill(payee)
    await entry.getByRole('combobox', { name: 'Category' }).selectOption({ index: 1 })
    await entry.getByRole('button', { name: 'Enter transaction' }).click()

    // Escape closes the sheet, not the detail under it.
    await changes.getByRole('button', { name: 'Split' }).click()
    await expect(sheet).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(sheet).toBeHidden()
    await expect(changes).toBeVisible()

    await changes.getByRole('button', { name: 'Split' }).click()
    await expect(save).toBeDisabled()
    await sheet.getByRole('button', { name: 'Add a line' }).click()
    await sheet.getByLabel('Line 1 amount').fill('3.33')
    await sheet.getByLabel('Line 2 amount').fill('3.33')
    await sheet.getByLabel('Line 2 category').selectOption({ index: 2 })
    await sheet.getByLabel('Line 3 category').selectOption({ index: 3 })
    await expect(remaining).toContainText('€3.34')
    await expect(save).toBeDisabled()
    if (size.width < 1024) expect(await smallTargets(page)).toEqual([])
    await sheet.getByRole('button', { name: 'Rest to line 3' }).click()
    await expect(sheet.getByLabel('Line 3 amount')).toHaveValue('3.34')
    await expect(remaining).toContainText('0.00')
    await save.click()

    await expect(sheet).toBeHidden()
    await expect(lines).toHaveCount(3)
    await expect(lines.last()).toContainText('3.34')
    await expect(changes.getByText('Split · 3 categories')).toBeVisible()
    await expect(changes.getByRole('button', { name: 'Edit split' })).toBeFocused()

    // Kept on reload, and editable: a line removed, its amount given to another.
    await page.reload()
    await changes.getByRole('button', { name: 'Edit split' }).click()
    await sheet.getByRole('button', { name: 'Remove line 3' }).click()
    await expect(save).toBeDisabled()
    await sheet.getByRole('button', { name: 'Rest to line 2' }).click()
    await expect(sheet.getByLabel('Line 2 amount')).toHaveValue('6.67')
    await save.click()
    await expect(lines).toHaveCount(2)
  }

  // Undo after a delete brings the split back.
  await detail.getByRole('button', { name: 'Delete' }).click()
  await page.getByRole('button', { name: 'Undo' }).click()
  await expect(
    page
      .getByRole('table', { name: 'Transactions' })
      .getByRole('row')
      .filter({ hasText: 'Fake Desk Store' }),
  ).toContainText('Split · 2 categories')
})
