// The Cash flow report on a desktop and a phone: its monthly table against the API's figures,
// money taken back out of savings, opening a month's parts and changing the period. The rows and
// account are its own, beside whatever the other specs left in the shared install.
import { devices, expect, test, type Page } from '@playwright/test'
import { money } from './app.js'
import { STORAGE_STATE } from './login-state.js'
import { smallTargets } from './look.js'
import { importRows, newAccount } from './review-rows.js'

test.use({ locale: 'en-US' })

interface CashFlowMonth {
  month: string
  income_minor: number
  spending_minor: number
  saved_minor: number
  left_over_minor: number
  income_categories: {
    category_id: number
    group_id: number
    name: string
    amount_minor: number
  }[]
  spending_groups: { group_id: number; name: string; spent_minor: number }[]
  uncategorized_minor?: number | null
}

interface Report {
  months: CashFlowMonth[]
}

async function get<T>(page: Page, path: string): Promise<T> {
  const response = await page.request.get(`/api/v1/${path}`)
  expect(response.ok(), path).toBe(true)
  return (await response.json()) as T
}

const monthName = (month: string) =>
  new Intl.DateTimeFormat('en-US', { month: 'short', year: 'numeric', timeZone: 'UTC' }).format(
    new Date(`${month}-01T00:00:00Z`),
  )

const headingFor = (itemMonth: string, current: string) =>
  itemMonth === current ? `${monthName(itemMonth)} so far` : monthName(itemMonth)

test('cash flow from the nav, its rows against the API, parts and the period', async ({
  page,
  browser,
}) => {
  const { month } = await get<{ month: string }>(page, 'budgets')
  const reportRange = (current: string, count: number) => {
    const [year, number] = [Number(current.slice(0, 4)), Number(current.slice(5))]
    const first = new Date(Date.UTC(year, number - count, 1)).toISOString().slice(0, 7)
    const end = new Date(Date.UTC(year, number, 0)).toISOString().slice(0, 10)
    return `from=${first}-01&to=${end}`
  }

  const create = async (path: string, data: object) => {
    const response = await page.request.post(`/api/v1/${path}`, { data })
    expect(response.ok(), path).toBe(true)
    return (await response.json()) as { id: number }
  }
  const group = await create('category-groups', { name: 'Fake cash flow group', kind: 'expense' })
  const category = await create('categories', {
    group_id: group.id,
    name: 'Fake cash flow category',
  })
  const savings = await create('accounts', {
    name: 'Fake cash flow savings',
    type: 'savings',
    role: 'tracking',
    balance_minor: 0,
  })

  await newAccount(page, 'Fake cash flow checking')
  await importRows(page, 'Fake cash flow checking', [
    `${month}-01,FAKE CASH FLOW DEPOSIT,-25.00`,
    `${month}-02,FAKE CASH FLOW WITHDRAWAL,1234567.89`,
    `${month}-03,FAKE CASH FLOW SPEND,-12.00`,
  ])
  const { transactions } = await get<{
    transactions: { id: number; raw_description: string }[]
  }>(page, 'transactions?q=FAKE+CASH+FLOW&limit=200')
  const idFor = (description: string) => {
    const row = transactions.find((transaction) => transaction.raw_description === description)
    if (row === undefined) throw new Error(`no row for ${description}`)
    return row.id
  }
  for (const description of ['FAKE CASH FLOW DEPOSIT', 'FAKE CASH FLOW WITHDRAWAL']) {
    const response = await page.request.put(
      `/api/v1/transactions/${String(idFor(description))}/transfer`,
      { data: { account_id: savings.id } },
    )
    expect(response.ok(), description).toBe(true)
  }
  const categorised = await page.request.put(
    `/api/v1/transactions/${String(idFor('FAKE CASH FLOW SPEND'))}/category`,
    { data: { category_id: category.id } },
  )
  expect(categorised.ok(), 'spend category').toBe(true)

  const phone = await (
    await browser.newContext({
      ...devices['Pixel 7'],
      viewport: { width: 360, height: 800 },
      locale: 'en-US',
      storageState: STORAGE_STATE,
    })
  ).newPage()

  const shown = async (count: number) => {
    const current = (await get<{ month: string }>(page, 'budgets')).month
    const report = await get<Report>(page, `reports/cash-flow?${reportRange(current, count)}`)
    return { current, report }
  }

  try {
    for (const [screen, isPhone] of [
      [page, false],
      [phone, true],
    ] as const) {
      if (!isPhone) await screen.setViewportSize({ width: 1024, height: 720 })
      await screen.goto('/transactions')
      if (isPhone) {
        await screen
          .getByRole('navigation', { name: 'Tabs' })
          .getByRole('link', { name: 'More' })
          .click()
        await screen.getByRole('main').getByRole('link', { name: 'Cash flow' }).click()
      } else {
        await screen
          .getByRole('navigation', { name: 'Sidebar' })
          .getByRole('group', { name: 'Reports' })
          .getByRole('link', { name: 'Cash flow' })
          .click()
      }
      await expect(screen.getByRole('heading', { level: 1 })).toHaveText('Cash flow')
      await expect(screen).toHaveURL(/\/reports\/cash-flow$/)

      const table = screen.getByRole('table', { name: 'Cash flow by month' })
      const initial = await shown(6)
      const monthRow = initial.report.months.find((item) => item.month === month)
      if (monthRow === undefined) throw new Error(`no report month for ${month}`)
      expect(monthRow.saved_minor).toBeLessThan(0)
      const row = table.locator('tbody tr').filter({ hasText: headingFor(month, initial.current) })
      await expect(row).toHaveCount(1)
      await expect(row.locator('td .tabular-nums')).toHaveText([
        money(monthRow.income_minor),
        money(monthRow.spending_minor),
        money(monthRow.saved_minor),
        money(monthRow.left_over_minor),
      ])
      await expect(row).toContainText('Taken out of savings')

      const headingState = await shown(6)
      await expect(table.getByRole('rowheader')).toHaveText(
        [...headingState.report.months]
          .reverse()
          .map((item) => headingFor(item.month, headingState.current)),
      )

      const widths = await screen.evaluate(() => ({
        scrollWidth: document.documentElement.scrollWidth,
        clientWidth: document.documentElement.clientWidth,
      }))
      expect(widths.scrollWidth).toBeLessThanOrEqual(widths.clientWidth)
      if (isPhone) expect(await smallTargets(screen)).toEqual([])

      await screen.getByLabel('Period').selectOption('last_3_months')
      await expect(screen).toHaveURL(/\/reports\/cash-flow\?period=last_3_months$/)
      const recent = await shown(3)
      const recentHeadings = [...recent.report.months]
        .reverse()
        .map((item) => headingFor(item.month, recent.current))
      await expect(table.getByRole('rowheader')).toHaveText(recentHeadings)

      const toggle = table
        .locator('tbody tr')
        .filter({ hasText: headingFor(month, recent.current) })
        .getByRole('button')
      await expect(toggle).toHaveAttribute('aria-expanded', 'false')
      const controls = await toggle.getAttribute('aria-controls')
      if (controls === null) throw new Error('the month button has no aria-controls')
      await toggle.click()
      await expect(toggle).toHaveAttribute('aria-expanded', 'true')
      const parts = screen.locator(`#${controls}`)
      await expect(parts).toBeVisible()
      await expect(parts.getByRole('heading', { name: 'Spending' })).toBeVisible()
      await expect(parts).toContainText('Fake cash flow group')
      await expect(parts).toContainText(money(1200))

      const afterOpen = await screen.evaluate(() => ({
        scrollWidth: document.documentElement.scrollWidth,
        clientWidth: document.documentElement.clientWidth,
      }))
      expect(afterOpen.scrollWidth).toBeLessThanOrEqual(afterOpen.clientWidth)
      if (isPhone) expect(await smallTargets(screen)).toEqual([])
    }
  } finally {
    await phone.context().close()
  }
})
