// The Transfers screen (docs/spec/m3-categorization-review.md#transfers-screen), on accounts of its
// own: two weak pairs, one confirmed and one rejected, and the confirmed one unmatched; then lone legs
// resolved each way.
import { expect, type Page, test } from '@playwright/test'
import { smallTargets } from './look.js'
import { ago, clearInbox, importRows, newAccount } from './review-rows.js'

test.use({ locale: 'en-US' })

test('a candidate is confirmed, another rejected, and a match undone', async ({ page }) => {
  const [from, to] = ['Fake transfers out', 'Fake transfers in']
  await newAccount(page, from)
  await newAccount(page, to)
  // So that the one page of Review read below has every row of this test's.
  await clearInbox(page)
  // Neither side says transfer, so the app only suggests them.
  await importRows(page, from, [
    `${ago(4)},DEMO MOVED ONE,-41.17`,
    `${ago(3)},DEMO BOUGHT TWO,-52.29`,
  ])
  await importRows(page, to, [`${ago(4)},DEMO CAME ONE,41.17`, `${ago(3)},DEMO REFUND TWO,52.29`])

  await page
    .getByRole('navigation', { name: 'Sidebar' })
    .getByRole('link', { name: 'Transfers' })
    .click()
  const candidates = page.getByRole('list', { name: 'Transfer candidates' })
  const recent = page.getByRole('list', { name: 'Recent transfers' })
  const pair = (list: typeof candidates, amount: string) =>
    list
      .getByRole('listitem')
      .filter({ hasText: `${from} →to ${to}` })
      .filter({ hasText: amount })
  await expect(pair(candidates, '41.17')).toBeVisible()
  await expect(pair(candidates, '52.29')).toBeVisible()

  await pair(candidates, '41.17').getByRole('button', { name: 'Confirm' }).click()
  await expect(page.getByRole('status').filter({ hasText: 'Transfer confirmed' })).toBeVisible()
  await expect(pair(candidates, '41.17')).toHaveCount(0)
  await expect(pair(recent, '41.17')).toBeVisible()

  // On a phone, from More.
  await page.setViewportSize({ width: 412, height: 839 })
  await page.goto('/more')
  await page.getByRole('main').getByRole('link', { name: 'Transfers' }).click()
  await expect(pair(candidates, '52.29')).toBeVisible()
  expect(await smallTargets(page)).toEqual([])
  await pair(candidates, '52.29').getByRole('button', { name: 'Not a transfer' }).click()
  await expect(page.getByRole('status').filter({ hasText: 'Not a transfer' })).toBeVisible()
  await expect(pair(candidates, '52.29')).toHaveCount(0)
  await expect(pair(recent, '52.29')).toHaveCount(0)

  // Both sides of the rejected pair wait in Review; the confirmed one's don't, until it's unmatched.
  const waiting = async () => {
    const response = await page.request.get('/api/v1/review?limit=100')
    const { items } = (await response.json()) as {
      items: { transaction: { raw_description: string } }[]
    }
    return items.map(({ transaction }) => transaction.raw_description)
  }
  const before = await waiting()
  expect(before).toEqual(expect.arrayContaining(['DEMO BOUGHT TWO', 'DEMO REFUND TWO']))
  expect(before).not.toContain('DEMO MOVED ONE')
  await pair(recent, '41.17').getByRole('button', { name: 'Unmatch' }).click()
  await expect(pair(recent, '41.17')).toHaveCount(0)
  expect(await waiting()).toEqual(expect.arrayContaining(['DEMO MOVED ONE', 'DEMO CAME ONE']))
})

/** Adds a balances-only account `name`. */
async function newFund(page: Page, name: string) {
  await newAccount(page, name)
  await page.getByRole('link', { name }).click()
  await page.getByRole('button', { name: 'Edit', exact: true }).click()
  await page.getByLabel('Balances only').check()
  await page.getByRole('button', { name: 'Save', exact: true }).click()
  await expect(page.getByLabel('Balances only')).toHaveCount(0)
}

test('a lone leg gets a category, another becomes a transfer', async ({ page }) => {
  const [from, fund] = ['Fake lone account', 'Fake balances fund']
  await newFund(page, fund)
  await newAccount(page, from)
  // Both say transfer, and neither has another side.
  await importRows(page, from, [
    `${ago(1)},DEMO LONE PMT ONE,-61.13`,
    `${ago(1)},DEMO LONE PMT TWO,-72.37`,
  ])

  await page.setViewportSize({ width: 412, height: 839 })
  await page.goto('/transfers')
  const lone = page.getByRole('list', { name: 'Lone legs' })
  const leg = (amount: string) => lone.getByRole('listitem').filter({ hasText: amount })
  await expect(leg('61.13')).toContainText('waiting for its other side until')
  expect(await smallTargets(page)).toEqual([])

  await leg('61.13')
    .getByRole('button', { name: /^Pick a category/ })
    .click()
  await page.getByRole('option').first().click()
  await expect(leg('61.13')).toHaveCount(0)
  await expect(leg('72.37')).toBeVisible()

  await leg('72.37')
    .getByRole('button', { name: /^Transfer to…/ })
    .click()
  const picker = page.getByRole('dialog', { name: 'Transfer to which account?' })
  // Only accounts that hold balances only.
  await expect(picker.getByRole('button', { name: from })).toHaveCount(0)
  await picker.getByRole('button', { name: fund }).click()
  await expect(page.getByRole('status').filter({ hasText: `Transfer to ${fund}` })).toBeVisible()
  await expect(leg('72.37')).toHaveCount(0)
  const made = page
    .getByRole('list', { name: 'Recent transfers' })
    .getByRole('listitem')
    .filter({ hasText: `${from} →to ${fund}` })
  await expect(made).toContainText(`No transaction in ${fund}.`)

  // Taken back: it's not waiting for a partner any more, so Review has it.
  await made.getByRole('button', { name: 'Unmatch' }).click()
  await expect(made).toHaveCount(0)
  await expect(leg('72.37')).toHaveCount(0)
})
