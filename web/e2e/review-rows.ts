// Rows waiting in Review, for the specs that work through them: imported from a CSV file into an
// account of their own, dated relative to today, since rows over 90 days old never reach Review.
import { expect, type Page } from '@playwright/test'

const now = Date.now()

/** `days` before today, as the file has it. */
export const ago = (days: number) => new Date(now - days * 86_400_000).toISOString().slice(0, 10)

/** Categorizes whatever waits in Review. */
export async function clearInbox(page: Page) {
  const { groups } = (await (await page.request.get('/api/v1/categories')).json()) as {
    groups: { categories: { id: number }[] }[]
  }
  const category_id = groups.flatMap((group) => group.categories)[0]?.id
  for (;;) {
    const { items } = (await (await page.request.get('/api/v1/review')).json()) as {
      items: { transaction: { id: number } }[]
    }
    if (items.length === 0) return
    for (const { transaction } of items) {
      const url = `/api/v1/transactions/${String(transaction.id)}/category`
      expect((await page.request.put(url, { data: { category_id } })).ok()).toBe(true)
    }
  }
}

/** Adds account `name`, with 100 in it. */
export async function newAccount(page: Page, name: string) {
  await page.goto('/accounts')
  await page.getByRole('button', { name: 'New account' }).click()
  const account = page.getByRole('form', { name: 'New account' })
  await account.getByLabel('Name').fill(name)
  await account.getByLabel("What's in it today?").fill('100')
  await account.getByRole('button', { name: 'Create account' }).click()
  await expect(account).toBeHidden()
}

/** Imports `rows` (`date,description,amount`) from a CSV file into account `name`. */
export async function importRows(page: Page, name: string, rows: string[]) {
  await page.goto('/import/file')
  await page.getByLabel('Account').selectOption({ label: name })
  await page.getByLabel('Bank file').setInputFiles({
    name: 'review.csv',
    mimeType: 'text/csv',
    buffer: Buffer.from(['Date,Description,Amount', ...rows].join('\n')),
  })
  const mapping = page.getByRole('region', { name: 'Mapping' })
  const preview = page.getByRole('region', { name: 'Preview' })
  await expect(mapping.or(preview)).toBeVisible()
  if (await mapping.isVisible()) await mapping.getByRole('button', { name: 'Preview' }).click()
  await preview.getByRole('button', { name: 'Import' }).click()
  await expect(page.getByRole('region', { name: 'Imported' })).toBeVisible()
}

/** Makes `rows` (`date,description,amount`) the only ones waiting, on a new account `name`. */
export async function onlyWaiting(page: Page, name: string, rows: string[]) {
  await newAccount(page, name)
  await clearInbox(page)
  await importRows(page, name, rows)
}
