// Merging payees on Settings › Rules & payees (docs/spec/m3-categorization-review.md#rules--payees):
// two fake payees, each with a row on an account of its own, become one; the row and the spelling
// move, and the merged name lands on the kept payee from then on. It runs last.
import { expect, test } from '@playwright/test'

test.use({ locale: 'en-US' })

test('merge two payees', async ({ page }) => {
  await page.goto('/accounts')
  await page.getByRole('button', { name: 'New account' }).click()
  const form = page.getByRole('form', { name: 'New account' })
  await form.getByLabel('Name').fill('Fake merge account')
  await form.getByLabel("What's in it today?").fill('100')
  await form.getByRole('button', { name: 'Create account' }).click()
  await expect(form).toBeHidden()

  const { accounts } = (await (await page.request.get('/api/v1/accounts')).json()) as {
    accounts: { id: number; name: string }[]
  }
  const { groups } = (await (await page.request.get('/api/v1/categories')).json()) as {
    groups: { categories: { id: number }[] }[]
  }
  const account = accounts.find(({ name }) => name === 'Fake merge account')
  const category = groups.flatMap(({ categories }) => categories)[0]
  async function enter(payee: string) {
    const answer = await page.request.post('/api/v1/transactions', {
      data: {
        account_id: account?.id,
        category_id: category?.id,
        date: new Date().toISOString().slice(0, 10),
        amount_minor: -500,
        payee,
      },
    })
    expect(answer.ok()).toBe(true)
  }
  await enter('Fake Florist')
  await enter('Fake Florist Annex')

  await page.goto('/settings/rules')
  await page.getByRole('searchbox', { name: 'Search payees' }).fill('fake florist')
  const name = (payee: string) => page.getByRole('button', { name: payee, exact: true })
  await name('Fake Florist Annex').click()
  const merge = page.getByRole('region', { name: 'Merge Fake Florist Annex' })
  await merge.getByRole('combobox', { name: 'Merge into' }).fill('Fake Florist')
  await page.getByRole('option', { name: 'Fake Florist', exact: true }).click()
  await merge.getByRole('button', { name: 'Merge…' }).click()
  await expect(merge.getByRole('group')).toBeFocused()
  await expect(merge.getByRole('group')).toBeInViewport()
  await merge.getByRole('button', { name: 'Merge into Fake Florist', exact: true }).click()

  const status = page.getByRole('region', { name: 'Payees', exact: true }).getByRole('status')
  await expect(status).toContainText('1 transaction moved')
  await expect(name('Fake Florist Annex')).toHaveCount(0)
  await expect(status).toBeFocused()
  await expect(status).toBeInViewport()
  await name('Fake Florist').click()
  const spellings = page.getByRole('region', { name: 'Spellings of Fake Florist' })
  await expect(spellings.getByRole('listitem')).toContainText(['fake florist annex'])

  // Entered under the old name, it lands on the kept payee.
  await enter('Fake Florist Annex')
  await page.goto('/transactions')
  const rows = page
    .getByRole('table', { name: 'Transactions' })
    .getByRole('row')
    .filter({ hasText: 'Fake merge account' })
  await expect(rows).toHaveCount(3)
  await expect(rows.filter({ hasText: 'Fake Florist Annex' })).toHaveCount(0)
})
