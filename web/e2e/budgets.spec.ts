// Settings › Budgets on both widths: a group's and a category's budget added, the cap warning, an
// amount changed for one window and from now on, a budget over several months, and removing one.
// The budgets are the install's own, so this runs on its own, a desktop first and then a phone.
// The household setup chose counts in euros.
import { devices, expect, test, type Page } from '@playwright/test'
import { STORAGE_STATE } from './login-state.js'
import { smallTargets } from './look.js'

const dialog = (page: Page) => page.getByRole('dialog', { name: 'Budget' })
const rows = (page: Page) => page.getByRole('list', { name: 'Budgets', exact: true })
const row = (page: Page, name: string) => rows(page).getByRole('listitem').filter({ hasText: name })
const save = (page: Page) => dialog(page).getByRole('button', { name: 'Save' }).click()

async function add(page: Page, what: string, amount: string) {
  await page.getByRole('button', { name: 'Add budget' }).click()
  await dialog(page).getByLabel('For', { exact: true }).selectOption({ label: what })
  await dialog(page).getByLabel('Amount').fill(amount)
}

async function change(page: Page, name: string, scope: string, amount: string) {
  await page.getByRole('button', { name: `Change ${name}` }).click()
  await dialog(page).getByLabel('Amount').fill(amount)
  await dialog(page).getByLabel(scope).check()
  await save(page)
  await expect(dialog(page)).toBeHidden()
}

test('budgets added, changed and removed on a desktop and a phone', async ({ page, browser }) => {
  await page.goto('/settings')
  await page.getByRole('main').getByRole('link', { name: 'Budgets' }).click()
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Budgets')
  await expect(page.getByText('No budgets yet.')).toBeVisible()

  // A monthly cap on a group, then a limit under it that's over the cap: warned, and saved.
  await add(page, 'Food (whole group)', '600')
  await save(page)
  await expect(row(page, 'Whole group')).toContainText('€600.00')

  await add(page, 'Groceries', '700')
  await expect(dialog(page).getByRole('complementary')).toContainText('You can still save.')
  await save(page)
  await expect(page.getByRole('status')).toContainText('more than its €600.00 cap')
  await expect(row(page, 'Groceries')).toContainText('€700.00')
  // Once the save's message is gone, the warning stays on the screen.
  await page.reload()
  await expect(page.getByRole('list', { name: 'Cap warnings' })).toBeVisible()

  await change(page, 'Groceries, Food', 'This window only', '500')
  await expect(row(page, 'Groceries')).toContainText('€500.00')
  await expect(page.getByRole('list', { name: 'Cap warnings' })).toHaveCount(0)
  await change(page, 'Food, Whole group', 'From now on', '650')
  await expect(row(page, 'Whole group')).toContainText('€650.00')

  // Over several months, the window's months show while it's set up.
  await add(page, 'Eating Out', '300')
  await dialog(page).getByLabel('Every N months').check()
  await dialog(page).getByLabel('Months in each window').fill('3')
  await expect(dialog(page).getByTestId('windows')).toContainText(
    /Windows: \w{3}( \d{4})?\s–\s\w{3} \d{4}/,
  )
  await save(page)
  await expect(row(page, 'Eating Out')).toContainText('Every 3 months')

  await page.getByRole('button', { name: 'Remove Eating Out, Food' }).click()
  await page.getByRole('alertdialog').getByRole('button', { name: 'Remove' }).click()
  await expect(row(page, 'Eating Out')).toHaveCount(0)

  // A phone: the form is a sheet, with full-size targets, and does the same.
  const phone = await (
    await browser.newContext({ ...devices['Pixel 7'], storageState: STORAGE_STATE })
  ).newPage()
  await phone.goto('/settings/budgets')
  await expect(row(phone, 'Groceries')).toContainText('€500.00')
  expect(await smallTargets(phone)).toEqual([])

  await add(phone, 'Gas', '120')
  expect(await smallTargets(phone)).toEqual([])
  const sheet = await dialog(phone).boundingBox()
  const screen = phone.viewportSize()
  expect(sheet && screen && Math.round(sheet.y + sheet.height)).toBe(screen?.height)
  await save(phone)
  await expect(row(phone, 'Gas')).toContainText('€120.00')
  await change(phone, 'Gas, Transportation', 'From now on', '140')
  await expect(row(phone, 'Gas')).toContainText('€140.00')

  await phone.getByRole('button', { name: 'Remove Gas, Transportation' }).click()
  await phone.getByRole('alertdialog').getByRole('button', { name: 'Remove' }).click()
  await expect(row(phone, 'Gas')).toHaveCount(0)
  await phone.context().close()
})
