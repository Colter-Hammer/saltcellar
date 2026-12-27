// The history re-check (docs/spec/m3-categorization-review.md#history-re-check): slips planted in
// two payees' history are found; on a phone one card is fixed and the other kept, after its history
// showed them marked on a desktop. On an account of its own.
import { devices, expect, test } from '@playwright/test'
import { smallTargets } from './look.js'
import { ago, importRows, newAccount } from './review-rows.js'

test.use({ locale: 'en-US' })

test('likely slips are fixed for one payee and kept for another', async ({ page }) => {
  const account = 'Fake re-check account'
  await newAccount(page, account)
  const rows = (payee: string) =>
    [8, 7, 6, 5, 4, 3, 2].map((days) => `${ago(days)},${payee},-${String(days)}.00`)
  await importRows(page, account, [...rows('DEMO SLIPPY KIOSK'), ...rows('DEMO STEADY KIOSK')])
  const { groups } = (await (await page.request.get('/api/v1/categories')).json()) as {
    groups: { hidden: boolean; categories: { id: number; name: string; hidden: boolean }[] }[]
  }
  const [usual, slip] = groups
    .filter((group) => !group.hidden)
    .flatMap((group) => group.categories.filter((category) => !category.hidden))
  if (!usual || !slip) throw new Error('categories missing')
  /** The payee's transactions, newest first. */
  const listed = async (payee: string) => {
    const url = `/api/v1/transactions?q=${payee}+Kiosk`
    const { transactions } = (await (await page.request.get(url)).json()) as {
      transactions: { id: number; category_id: number | null }[]
    }
    return transactions
  }
  for (const payee of ['Slippy', 'Steady']) {
    // The two oldest are the slips.
    for (const [index, { id }] of (await listed(payee)).entries()) {
      const url = `/api/v1/transactions/${String(id)}/category`
      const category_id = index < 5 ? usual.id : slip.id
      expect((await page.request.put(url, { data: { category_id } })).ok()).toBe(true)
    }
  }

  await page.goto('/transactions')
  await page.getByRole('link', { name: 'Re-check history' }).click()
  const slippy = page.getByRole('region', { name: 'Demo Slippy Kiosk' })
  const steady = page.getByRole('region', { name: 'Demo Steady Kiosk' })
  await expect(slippy).toContainText('(5 of 7). 2 are labelled otherwise.')
  await expect(steady).toContainText('(5 of 7). 2 are labelled otherwise.')

  await steady.getByRole('link', { name: 'History' }).click()
  const table = page.getByRole('table', { name: 'Transactions' })
  await expect(table.getByText('Likely slip')).toHaveCount(2)
  await expect(table.getByRole('link')).toHaveCount(7)
  await expect(
    page.getByRole('button', { name: 'Remove payee filter: Demo Steady Kiosk' }),
  ).toBeVisible()
  await page.getByRole('link', { name: 'Back to History re-check' }).click()

  await page.setViewportSize(devices['Pixel 7'].viewport)
  await slippy.getByRole('button', { name: 'One by one' }).click()
  await expect(slippy.getByRole('listitem')).toHaveCount(2)
  await expect(slippy.getByRole('listitem').first()).toContainText('−€7.00')
  expect(await smallTargets(page)).toEqual([])
  await slippy.getByRole('button', { name: 'Fix all' }).click()
  await expect(page.getByRole('main')).toContainText('Demo Slippy Kiosk: 2 transactions fixed to')
  // Two corrections suggest a rule.
  const offer = page.getByRole('region', { name: 'Make a rule' })
  await expect(offer).toContainText('If payee is Demo Slippy Kiosk')
  await page.waitForTimeout(500)
  await offer.getByRole('button', { name: 'Later' }).click()
  await expect(slippy).toBeHidden()

  await page.waitForTimeout(500)
  await steady.getByRole('button', { name: 'Keep all' }).click()
  await expect(page.getByRole('main')).toContainText('Demo Steady Kiosk: 2 transactions kept as')
  await expect(steady).toBeHidden()
  // The two kept cost more than any of the others, which suggests a rule too.
  await expect(offer).toContainText('If payee is Demo Steady Kiosk')
  await expect(offer).toContainText('to −€7.00')

  await page.reload()
  await expect(page.getByRole('main')).not.toContainText('Checking your history')
  await expect(slippy).toBeHidden()
  await expect(steady).toBeHidden()
  const categories = async (payee: string) =>
    (await listed(payee)).map(({ category_id }) => category_id)
  expect(new Set(await categories('Slippy'))).toEqual(new Set([usual.id]))
  expect((await categories('Steady')).slice(5)).toEqual([slip.id, slip.id])
})
