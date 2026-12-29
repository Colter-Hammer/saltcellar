// The Spending report on a desktop and a phone: its rows against the API's figures, a net refund
// among them, and the way from a group through its category to the transactions. The groups and
// rows are its own, beside whatever the specs before it spent.
import { devices, expect, test, type Page } from '@playwright/test'
import { STORAGE_STATE } from './login-state.js'
import { smallTargets } from './look.js'
import { importRows, newAccount } from './review-rows.js'

test.use({ locale: 'en-US' })

const euros = (minor: number) =>
  new Intl.NumberFormat('en-US', { style: 'currency', currency: 'EUR' })
    .format(minor / 100)
    .replace('-', '−')

interface Report {
  groups: { name: string; spent_minor: number }[]
  uncategorized_minor: number | null
  total_minor: number
}

async function get<T>(page: Page, path: string): Promise<T> {
  const response = await page.request.get(`/api/v1/${path}`)
  expect(response.ok(), path).toBe(true)
  return (await response.json()) as T
}

/** The list's rows, however the screen's width shows them. */
const listed = (page: Page, payee: string) =>
  page.getByRole('main').getByRole('link', { name: new RegExp(payee, 'i') })

test('from the report through a group and a category to the transactions', async ({
  page,
  browser,
}) => {
  const { month } = await get<{ month: string }>(page, 'budgets')
  const [year, number] = [Number(month.slice(0, 4)), Number(month.slice(5))]
  const monthsAgo = (count: number) =>
    new Date(Date.UTC(year, number - 1 - count, 1)).toISOString().slice(0, 7)
  const end = new Date(Date.UTC(year, number, 0)).toISOString().slice(0, 10)

  const create = async (path: string, data: object) => {
    const response = await page.request.post(`/api/v1/${path}`, { data })
    expect(response.ok(), path).toBe(true)
    return (await response.json()) as { id: number }
  }
  const group = async (name: string, category: string) => {
    const { id } = await create('category-groups', { name, kind: 'expense' })
    const { id: categoryId } = await create('categories', { group_id: id, name: category })
    return { name, category, categoryId }
  }
  const food = await group('Fake report group', 'Fake report category')
  const refunds = await group('Fake refund group', 'Fake refund category')

  await newAccount(page, 'Fake report account')
  await importRows(page, 'Fake report account', [
    `${month}-01,DEMO REPORT NOW,-12.00`,
    `${monthsAgo(2)}-02,DEMO REPORT EARLIER,-30.00`,
    `${monthsAgo(3)}-02,DEMO REPORT TOO OLD,-99.00`,
    `${month}-01,DEMO REPORT REFUND,45.00`,
  ])
  const { transactions } = await get<{
    transactions: { id: number; raw_description: string }[]
  }>(page, 'transactions?q=DEMO+REPORT')
  for (const { id, raw_description } of transactions) {
    const { categoryId } = raw_description === 'DEMO REPORT REFUND' ? refunds : food
    const url = `/api/v1/transactions/${String(id)}/category`
    expect((await page.request.put(url, { data: { category_id: categoryId } })).ok()).toBe(true)
  }

  const range = `from=${monthsAgo(2)}-01&to=${end}`
  const report = await get<Report>(page, `reports/spending?${range}`)
  const sum = report.groups.reduce((total, g) => total + g.spent_minor, 0)
  expect(sum + (report.uncategorized_minor ?? 0)).toBe(report.total_minor)

  const phone = await (
    await browser.newContext({
      ...devices['Pixel 7'],
      locale: 'en-US',
      storageState: STORAGE_STATE,
    })
  ).newPage()
  for (const [screen, isPhone] of [
    [page, false],
    [phone, true],
  ] as const) {
    await screen.goto('/transactions')
    if (isPhone) {
      await screen
        .getByRole('navigation', { name: 'Tabs' })
        .getByRole('link', { name: 'More' })
        .click()
      await screen.getByRole('main').getByRole('link', { name: 'Spending' }).click()
    } else {
      await screen
        .getByRole('navigation', { name: 'Sidebar' })
        .getByRole('group', { name: 'Reports' })
        .getByRole('link', { name: 'Spending' })
        .click()
    }
    await expect(screen.getByRole('heading', { level: 1 })).toHaveText('Spending')

    await screen.getByLabel('Period').selectOption('last_3_months')
    await expect(screen).toHaveURL(/\/reports\/spending\?period=last_3_months$/)
    const total = screen.getByRole('region', { name: 'Total' })
    await expect(total).toContainText(euros(report.total_minor))
    const groups = screen.getByRole('list', { name: 'Spending by group' })
    await expect(groups.getByRole('listitem')).toHaveCount(
      report.groups.length + (report.uncategorized_minor === null ? 0 : 1),
    )
    for (const { name, spent_minor } of report.groups) {
      await expect(groups.getByRole('link', { name: new RegExp(name) })).toContainText(
        euros(spent_minor),
      )
    }
    await expect(groups.getByRole('link', { name: new RegExp(refunds.name) })).toContainText(
      `${euros(-4500)}Net money in`,
    )
    if (isPhone) expect(await smallTargets(screen)).toEqual([])

    await groups.getByRole('link', { name: new RegExp(food.name) }).click()
    await expect(screen).toHaveURL(/period=last_3_months&group=\d+$/)
    await expect(total).toContainText(euros(4200))
    const categories = screen.getByRole('list', { name: `${food.name} categories` })
    await expect(categories.getByRole('link')).toHaveText([new RegExp(`${food.category}.*100%`)])
    if (isPhone) expect(await smallTargets(screen)).toEqual([])

    await categories.getByRole('link', { name: new RegExp(food.category) }).click()
    await expect(screen).toHaveURL(/\/transactions\?.*counted=true/)
    await expect(listed(screen, 'DEMO REPORT NOW')).toBeVisible()
    await expect(listed(screen, 'DEMO REPORT EARLIER')).toBeVisible()
    await expect(listed(screen, 'DEMO REPORT TOO OLD')).toHaveCount(0)

    // Back is the group, and All groups the report.
    await screen.goBack()
    await expect(categories).toBeVisible()
    await screen.getByRole('link', { name: 'All groups' }).click()
    await expect(groups).toBeVisible()
  }
  await phone.context().close()
})
