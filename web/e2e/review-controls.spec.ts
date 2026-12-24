// Review's controls beside the pick (docs/spec/m3-categorization-review.md#review): Skip, Undo, the
// progress bar, Split, Transfer, Always review and the merge prompt, on rows of its own.
import { expect, test } from '@playwright/test'
import { smallTargets } from './look.js'
import { ago, newAccount, onlyWaiting } from './review-rows.js'

test.use({ locale: 'en-US' })

test('skip, undo, split, transfer, always review and merge', async ({ page }) => {
  await newAccount(page, 'Fake other side')
  await onlyWaiting(page, 'Fake controls account', [
    `${ago(9)},QUIBBLEMART,-14.00`,
    `${ago(8)},ZANZIFRUIT,-9.25`,
    `${ago(7)},QUIBBLEMART ANNEX,-22.50`,
  ])
  const card = page.getByRole('article')
  const payee = card.getByRole('heading')
  const button = (name: string) => card.getByRole('button', { name, exact: true })
  const undo = page.getByRole('button', { name: /^Undo/ })
  const progress = page.getByTestId('review-progress')
  const bar = page.getByRole('progressbar', { name: 'Reviewed' })
  const inbox = async () => (await page.request.get('/api/v1/review')).json() as Promise<unknown>

  await page.setViewportSize({ width: 412, height: 839 })
  await page.goto('/review')
  await expect(payee).toHaveText('Quibblemart')
  await expect(progress).toHaveText('0 of 3 done')
  await expect(undo).toBeDisabled()
  expect(await smallTargets(page)).toEqual([])

  // Skipped ones come back after the rest, in turn; Undo takes the last skip back.
  await button('Skip').click()
  await expect(payee).toHaveText('Zanzifruit')
  await expect(payee).toBeFocused()
  await button('Skip').click()
  await expect(payee).toHaveText('Quibblemart Annex')
  await button('Skip').click()
  await expect(payee).toHaveText('Quibblemart')
  await expect(progress).toHaveText('0 of 3 done')
  await undo.click()
  await expect(payee).toHaveText('Quibblemart Annex')
  await expect(undo).toBeDisabled()
  // A new visit starts from the oldest.
  await page.reload()
  await expect(payee).toHaveText('Quibblemart')

  // A pick, undone: the inbox is exactly what it was.
  const before = await inbox()
  await button('Other category').click()
  await page.getByRole('option').first().click()
  await expect(payee).toHaveText('Zanzifruit')
  await expect(progress).toHaveText('1 of 3 done')
  await expect(bar).toHaveAttribute('aria-valuenow', '1')
  await undo.click()
  await expect(payee).toHaveText('Quibblemart')
  await expect(payee).toBeFocused()
  await expect(progress).toHaveText('0 of 3 done')
  expect(await inbox()).toEqual(before)

  // A split, undone, then for good.
  const sheet = page.getByRole('dialog', { name: 'Split transaction' })
  for (const again of [true, false]) {
    await button('Split').click()
    await sheet.getByLabel('Line 1 category').selectOption({ index: 1 })
    await sheet.getByLabel('Line 1 amount').fill('4.00')
    await sheet.getByLabel('Line 2 category').selectOption({ index: 2 })
    await sheet.getByRole('button', { name: 'Rest to line 2' }).click()
    await sheet.getByRole('button', { name: 'Save split' }).click()
    await expect(sheet).toBeHidden()
    await expect(payee).toHaveText('Zanzifruit')
    await expect(page.getByText('Quibblemart: Split · 2 categories')).toBeVisible()
    if (!again) break
    await undo.click()
    await expect(payee).toHaveText('Quibblemart')
    expect(await inbox()).toEqual(before)
  }

  // A transfer with another account, undone.
  const waiting = await inbox()
  await button('Transfer').click()
  const picker = page.getByRole('dialog', { name: 'Transfer to which account?' })
  await expect(picker.getByRole('button', { name: 'Fake controls account' })).toHaveCount(0)
  expect(await smallTargets(page)).toEqual([])
  await picker.getByRole('button', { name: 'Fake other side' }).click()
  await expect(payee).toHaveText('Quibblemart Annex')
  await expect(page.getByText('Zanzifruit: Transfer to Fake other side')).toBeVisible()
  await expect(progress).toHaveText('2 of 3 done')
  await undo.click()
  await expect(payee).toHaveText('Zanzifruit')
  expect(await inbox()).toEqual(waiting)

  // Always review is the payee's setting, saved at once and kept.
  const always = card.getByRole('checkbox', { name: 'Always review Zanzifruit' })
  await expect(always).not.toBeChecked()
  await always.click()
  await expect(always).toBeChecked()
  await page.reload()
  await expect(payee).toHaveText('Zanzifruit')
  await expect(always).toBeChecked()
  await always.click()
  await expect(always).not.toBeChecked()

  // The look-alike, on a desktop: merging asks first, then the card is under the kept payee.
  await page.setViewportSize({ width: 1280, height: 720 })
  await button('Skip').click()
  await expect(payee).toHaveText('Quibblemart Annex')
  await expect(card).toContainText('Same as Quibblemart?')
  await button('Merge Quibblemart Annex into Quibblemart').click()
  const asking = card.getByRole('group', { name: 'Confirm merging' })
  await expect(asking).toBeFocused()
  await asking.getByRole('button', { name: 'Cancel' }).click()
  await expect(button('Merge Quibblemart Annex into Quibblemart')).toBeFocused()
  await button('Merge Quibblemart Annex into Quibblemart').click()
  await asking.getByRole('button', { name: 'Merge into Quibblemart' }).click()
  await expect(payee).toHaveText('Quibblemart')
  await expect(card).toContainText('QUIBBLEMART ANNEX')
  await expect(card).not.toContainText('Same as')
  await expect(page.getByText('1 transaction moved.')).toBeVisible()
})
