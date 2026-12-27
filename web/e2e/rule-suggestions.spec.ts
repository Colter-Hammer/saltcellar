// The rules the app suggests (docs/spec/m3-categorization-review.md#rule-suggestions): correcting a
// payee twice in Review, on a phone, brings a Make a rule? card, whose rule is saved and applied; one
// brought from a transaction's detail, on a desktop, is dismissed and stays so. On rows of its own.
import { devices, expect, test } from '@playwright/test'
import { smallTargets } from './look.js'
import { ago, importRows, newAccount, onlyWaiting } from './review-rows.js'

test.use({ locale: 'en-US' })

test('a payee corrected twice in Review suggests a rule', async ({ page }) => {
  await onlyWaiting(
    page,
    'Fake suggestions account',
    [9, 8, 7, 6, 5].map((days) => `${ago(days)},DEMO HINTED KIOSK,-${String(days)}.00`),
  )
  await page.setViewportSize(devices['Pixel 7'].viewport)
  await page.goto('/review')
  const card = page.getByRole('article')
  const options = page.getByRole('dialog', { name: 'Choose a category' }).getByRole('option')
  /** Picks the option at `index` for the transaction of `days` ago. */
  const pick = async (days: number, index: number) => {
    await expect(card).toContainText(`−€${String(days)}.00`)
    await card.getByRole('button', { name: 'Other category' }).click()
    const name = await options.nth(index).innerText()
    await options.nth(index).click()
    return name
  }
  await pick(9, 0)
  await pick(8, 0)
  // Twice not what it suggests first.
  await pick(7, 1)
  const category = (await pick(6, 1)).split('\n')[0] ?? ''

  const offer = page.getByRole('region', { name: 'Make a rule' })
  await expect(offer.getByRole('heading', { name: 'Make a rule?' })).toBeFocused()
  await expect(offer).toContainText('If payee is Demo Hinted Kiosk')
  await expect(offer).toContainText(`Then set category to ${category}`)
  await expect(card).toBeHidden()
  expect(await smallTargets(page)).toEqual([])

  await page.waitForTimeout(500)
  await offer.getByRole('button', { name: 'Accept' }).click()
  const name = `Demo Hinted Kiosk: ${category}`
  await expect(offer.getByLabel('Name')).toHaveValue(name)
  await expect(offer.getByRole('combobox', { name: 'Payee' })).toHaveValue('Demo Hinted Kiosk')
  await expect(offer.getByLabel('Category', { exact: true })).not.toHaveValue('')
  await offer.getByRole('button', { name: 'Save rule' }).click()
  // The one still waiting.
  await expect(offer).toContainText('Apply to 1 past transaction?')
  await offer.getByRole('button', { name: 'Apply' }).click()
  await expect(page.getByText(`Applied ${name} to 1 transaction.`)).toBeVisible()
  await expect(page.getByText('Nothing to review.')).toBeVisible()

  await page.goto('/settings/rules')
  await expect(page.getByRole('list', { name: 'Rules', exact: true })).toContainText(name)
  await expect(page.getByRole('region', { name: 'Suggested rules' })).not.toContainText('Hinted')
})

test('a dismissed suggestion stays dismissed', async ({ page }) => {
  const account = 'Fake dismissals account'
  await newAccount(page, account)
  await importRows(
    page,
    account,
    [4, 3, 2].map((days) => `${ago(days)},DEMO SHUNNED KIOSK,-${String(days)}.00`),
  )
  const { transactions } = (await (
    await page.request.get('/api/v1/transactions?q=Shunned+Kiosk')
  ).json()) as { transactions: { id: number }[] }
  const { groups } = (await (await page.request.get('/api/v1/categories')).json()) as {
    groups: { hidden: boolean; categories: { id: number; hidden: boolean }[] }[]
  }
  const [had, right] = groups
    .filter((group) => !group.hidden)
    .flatMap((group) => group.categories.filter((category) => !category.hidden))
  const [first, second, third] = transactions
  if (!had || !right || !first || !second || !third) throw new Error('rows or categories missing')
  const set = async (id: number, category_id: number) => {
    const url = `/api/v1/transactions/${String(id)}/category`
    expect((await page.request.put(url, { data: { category_id } })).ok()).toBe(true)
  }
  for (const { id } of transactions) await set(id, had.id)
  await set(first.id, right.id)

  const offer = page.getByRole('region', { name: 'Make a rule' })
  const changes = page.getByRole('form', { name: 'Changes' })
  /** Corrects a transaction in its detail. */
  const correct = async (id: number) => {
    await page.goto(`/transactions/${String(id)}`)
    await changes.getByLabel('Category', { exact: true }).selectOption(String(right.id))
    await changes.getByRole('button', { name: 'Save' }).click()
    await expect(page.getByLabel('Details')).toContainText('Set by')
  }
  await correct(second.id)
  await expect(offer).toContainText('If payee is Demo Shunned Kiosk')
  const suggested = page.getByRole('region', { name: 'Suggested rules' })
  await page.goto('/settings/rules')
  const row = suggested.getByRole('listitem').filter({ hasText: 'Demo Shunned Kiosk' })
  await row.getByRole('button', { name: 'Dismiss' }).click()
  await expect(suggested.getByRole('status')).toHaveText('Suggestion dismissed.')
  await expect(row).toBeHidden()

  const reloaded = page.waitForResponse((response) => response.url().endsWith('/rule-suggestions'))
  await correct(third.id)
  await reloaded
  await expect(offer).toBeHidden()
  await page.goto('/settings/rules')
  await expect(page.getByRole('list', { name: 'Payees' })).toBeVisible()
  await expect(row).toBeHidden()
})
