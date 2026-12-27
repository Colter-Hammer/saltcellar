// The rule editor on Settings › Rules & payees (docs/spec/m3-categorization-review.md#4-rules): a
// rule is added on a desktop and applied to the past rows it was offered for, then changed on a
// phone and applied again. The row a person categorized stays as it was. On rows of its own.
import { devices, expect, test } from '@playwright/test'
import { smallTargets } from './look.js'
import { ago, importRows, newAccount } from './review-rows.js'

test.use({ locale: 'en-US' })

test('a rule is added, changed and applied to past transactions', async ({ page }) => {
  const account = 'Fake rule account'
  await newAccount(page, account)
  await importRows(page, account, [
    `${ago(9)},DEMO RULED PUMP,-20.00`,
    `${ago(8)},DEMO RULED PUMP,-30.00`,
    `${ago(7)},DEMO RULED PUMP,-40.00`,
    `${ago(6)},DEMO RULED PUMP,-90.00`,
  ])
  const { groups } = (await (await page.request.get('/api/v1/categories')).json()) as {
    groups: { hidden: boolean; categories: { id: number; name: string; hidden: boolean }[] }[]
  }
  const [mine, first, second] = groups
    .filter((group) => !group.hidden)
    .flatMap((group) => group.categories.filter((category) => !category.hidden))
  if (!mine || !first || !second) throw new Error('the install has too few categories')

  /** Each row's amount and category, by amount. */
  const filed = async () => {
    const url = '/api/v1/transactions?q=Ruled+Pump'
    const { transactions } = (await (await page.request.get(url)).json()) as {
      transactions: { id: number; amount_minor: number; category_id: number | null }[]
    }
    return transactions.sort((a, b) => b.amount_minor - a.amount_minor)
  }
  const categories = async () => (await filed()).map((row) => row.category_id)
  const byHand = (await filed())[0]
  const set = await page.request.put(`/api/v1/transactions/${String(byHand?.id)}/category`, {
    data: { category_id: mine.id },
  })
  expect(set.ok()).toBe(true)
  expect(await categories()).toEqual([mine.id, null, null, null])

  await page.goto('/settings/rules')
  await page.getByRole('button', { name: 'New rule' }).click()
  const form = page.getByRole('form', { name: 'New rule' })
  await form.getByRole('button', { name: 'Save rule' }).click()
  await expect(form).toContainText('Choose a payee.')
  await form.getByLabel('Name').fill('Fake pump rule')
  await form.getByRole('combobox', { name: 'Payee' }).fill('ruled pump')
  await page.getByRole('option', { name: 'Demo Ruled Pump' }).click()
  await form.getByRole('button', { name: 'Add condition' }).click()
  await form.getByLabel('Condition 2', { exact: true }).selectOption('Amount is between')
  await form.getByLabel('From').fill('10')
  await form.getByLabel('To', { exact: true }).fill('50.00')
  await form.getByLabel('Category', { exact: true }).selectOption(String(first.id))
  await form.getByRole('button', { name: 'Save rule' }).click()

  // The one set by hand and the one out of range aren't counted, nor changed.
  const offer = page.getByRole('group', { name: /Saved Fake pump rule/ })
  await expect(offer).toBeFocused()
  await expect(offer).toContainText('Apply to 2 past transactions?')
  await offer.getByRole('button', { name: 'Apply' }).click()
  const said = page.getByRole('status').filter({ hasText: 'Applied Fake pump rule' })
  await expect(said).toHaveText('Applied Fake pump rule to 2 transactions.')
  expect(await categories()).toEqual([mine.id, first.id, first.id, null])

  // Changed on a phone, it takes the rows it had categorized with it.
  await page.setViewportSize(devices['Pixel 7'].viewport)
  await page.reload()
  await page.getByRole('button', { name: 'Edit Fake pump rule' }).click()
  const edit = page.getByRole('form', { name: 'Edit Fake pump rule' })
  await expect(edit.getByRole('combobox', { name: 'Payee' })).toHaveValue('Demo Ruled Pump')
  await expect(edit.getByLabel('From')).toHaveValue('10.00')
  expect(await smallTargets(page)).toEqual([])
  await edit.getByLabel('To', { exact: true }).fill('100')
  await edit.getByLabel('Category', { exact: true }).selectOption(String(second.id))
  await edit.getByRole('button', { name: 'Save rule' }).click()
  await expect(offer).toContainText('Apply to 3 past transactions?')
  await offer.getByRole('button', { name: 'Apply' }).click()
  await expect(said).toHaveText('Applied Fake pump rule to 3 transactions.')
  expect(await categories()).toEqual([mine.id, second.id, second.id, second.id])

  await page.goto('/transactions?q=Ruled+Pump')
  await page
    .getByRole('link', { name: /Demo Ruled Pump/ })
    .first()
    .click()
  await expect(page.getByText('rule: Fake pump rule')).toBeVisible()
})
