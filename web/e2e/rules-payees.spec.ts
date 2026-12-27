// Settings › Rules & payees: the starter categories' always-review payees show as such, search
// narrows the list, and a changed setting outlasts a reload; a rule is turned off and deleted. Each
// layout works a payee and a rule of its own, since both run at once on one install.
import { expect, test } from '@playwright/test'
import { smallTargets } from './look.js'

test.use({ locale: 'en-US' })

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

test('a rule is turned off, then deleted', async ({ page, isMobile }) => {
  const name = isMobile ? 'Fake phone rule' : 'Fake desktop rule'
  const { payees } = (await (await page.request.get('/api/v1/payees')).json()) as {
    payees: { id: number; name: string }[]
  }
  const { groups } = (await (await page.request.get('/api/v1/categories')).json()) as {
    groups: { categories: { id: number; name: string }[] }[]
  }
  const payee = payees.find((one) => one.name === 'Target')
  const category = groups.flatMap(({ categories }) => categories)[0]
  const added = await page.request.post('/api/v1/rules', {
    data: {
      name,
      conditions: [
        { type: 'payee_is', payee_id: payee?.id },
        { type: 'amount_between', from_minor: -2000, to_minor: -500 },
      ],
      actions: [{ type: 'set_category', category_id: category?.id }],
    },
  })
  expect(added.status()).toBe(201)

  await page.goto('/settings/rules')
  const rule = page
    .getByRole('list', { name: 'Rules' })
    .getByRole('listitem')
    .filter({ hasText: name })
  await expect(rule).toContainText('If payee is Target and amount is from −€20.00 to −€5.00')
  await expect(rule).toContainText(`Then set category to ${category?.name ?? ''}`)

  // Off, then on again: each is saved.
  const enabled = rule.getByRole('checkbox', { name: `Enabled: ${name}` })
  await expect(enabled).toBeChecked()
  for (const on of [false, true]) {
    const saved = page.waitForResponse((response) => response.url().endsWith('/enabled'))
    await enabled.setChecked(on)
    expect((await saved).status()).toBe(204)
    await page.reload()
    await expect(enabled).toBeChecked({ checked: on })
  }

  // Asked first: cancelled, it stays.
  const ask = rule.getByRole('button', { name: `Delete ${name}` })
  const question = rule.getByRole('alertdialog')
  await ask.click()
  await expect(question).toBeFocused()
  if (isMobile) expect(await smallTargets(page)).toEqual([])
  await question.getByRole('button', { name: 'Cancel' }).click()
  await expect(ask).toBeFocused()
  await ask.click()
  await question.getByRole('button', { name: 'Delete' }).click()
  await expect(page.getByRole('status').filter({ hasText: `Deleted ${name}.` })).toBeFocused()
  await expect(rule).toHaveCount(0)

  await page.reload()
  // The other layout's rule may still be there.
  const list = page.getByRole('list', { name: 'Rules' })
  await expect(list.or(page.getByText('No rules yet.'))).toBeVisible()
  await expect(rule).toHaveCount(0)
  const { rules } = (await (await page.request.get('/api/v1/rules')).json()) as {
    rules: { name: string }[]
  }
  expect(rules.map((left) => left.name)).not.toContain(name)
})
