// Settings › Rules & payees: the starter categories' always-review payees show as such, search
// narrows the list, and a changed setting outlasts a reload. Each layout works a payee of its own,
// since both run at once on one install.
import { expect, test } from '@playwright/test'

test('a payee is set to Always review', async ({ page, isMobile }) => {
  const name = isMobile ? 'Walmart' : 'Target'
  await page.goto('/settings')
  await page.getByRole('main').getByRole('link', { name: 'Rules & payees' }).click()

  const setting = page.getByRole('combobox', { name: `Review setting for ${name}` })
  const rows = page.getByRole('list', { name: 'Payees' }).getByRole('listitem')
  await page.getByRole('searchbox', { name: 'Search payees' }).fill(name.toUpperCase())
  await expect(rows).toHaveCount(1)
  // Seeded by the starter categories.
  await expect(setting).toHaveValue('always')

  // Off it, then back to it: each is saved.
  for (const mode of ['auto', 'always']) {
    const saved = page.waitForResponse((response) => response.url().endsWith('/review-mode'))
    await setting.selectOption(mode)
    expect((await saved).status()).toBe(204)
    await page.reload()
    await expect(setting).toHaveValue(mode)
  }
})
