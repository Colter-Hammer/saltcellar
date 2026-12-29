// The Budget screen on a desktop and a phone: its bars against the API's figures this month and
// last, the month picker, a row's edit form, and the transactions a spent amount opens, split
// lines included. The rows are on an account of its own, under budgets of its own from last month,
// beside whatever Settings › Budgets left. The household setup chose counts in euros.
import { devices, expect, test, type Page } from '@playwright/test'
import { STORAGE_STATE } from './login-state.js'
import { smallTargets } from './look.js'
import { importRows, newAccount } from './review-rows.js'

test.use({ locale: 'en-US' })

const euros = (minor: number) =>
  new Intl.NumberFormat('en-US', { style: 'currency', currency: 'EUR' })
    .format(minor / 100)
    .replace('-', '−')

interface Progress {
  target_minor: number
  spent_minor: number
}
interface Actuals {
  groups: {
    name: string
    budget: { progress: Progress & { status: string } } | null
    categories: { name: string; budget: { progress: Progress & { status: string } } }[]
  }[]
  total: Progress | null
}

async function get<T>(page: Page, path: string): Promise<T> {
  const response = await page.request.get(`/api/v1/${path}`)
  expect(response.ok(), path).toBe(true)
  return (await response.json()) as T
}

/** Every bar on screen says the API's figures for `month`. */
async function barsMatch(page: Page, month: string) {
  const { groups, total } = await get<Actuals>(page, `budgets/actuals?month=${month}`)
  const bars = [
    ...(total ? [{ name: 'Month total', progress: total }] : []),
    ...groups.flatMap((group) => [
      ...(group.budget ? [{ name: group.name, progress: group.budget.progress }] : []),
      ...group.categories.map((c) => ({ name: c.name, progress: c.budget.progress })),
    ]),
  ]
  await expect(page.getByRole('meter')).toHaveCount(bars.length)
  for (const { name, progress } of bars) {
    await expect(page.getByRole('meter', { name: `${name} budget`, exact: true })).toHaveAttribute(
      'aria-valuetext',
      new RegExp(
        `^${euros(progress.spent_minor)} spent of ${euros(progress.target_minor)},`.replace(
          /\./g,
          '\\.',
        ),
      ),
    )
  }
}

/** Sorted by risk, every bar of `month` is in the strip of group bars or its status's section. */
async function sectionsMatch(page: Page, month: string) {
  const { groups } = await get<Actuals>(page, `budgets/actuals?month=${month}`)
  const main = page.getByRole('main')
  const inRegion = (region: string, name: string) =>
    main
      .getByRole('region', { name: region, exact: true })
      .getByRole('meter', { name: `${name} budget`, exact: true })
  const labels: Record<string, string> = {
    over: 'Over',
    ahead_of_pace: 'Ahead of pace',
    on_track: 'On track',
  }
  for (const group of groups) {
    if (group.budget) await expect(inRegion('Group budgets', group.name)).toBeVisible()
    for (const { name, budget } of group.categories) {
      await expect(inRegion(labels[budget.progress.status] ?? '', name)).toBeVisible()
    }
  }
  await barsMatch(page, month)
}

const spent = (page: Page, name: string) =>
  page.getByRole('link', { name: new RegExp(`spent on ${name}: show transactions$`) })

/** The list's rows, however the screen's width shows them. */
const listed = (page: Page, payee: string) =>
  page.getByRole('main').getByRole('link', { name: new RegExp(payee, 'i') })

test('the bars, the month picker, the form and the way to Transactions', async ({
  page,
  browser,
}) => {
  const { month } = await get<{ month: string }>(page, 'budgets')
  const [year, number] = [Number(month.slice(0, 4)), Number(month.slice(5))]
  const last = new Date(Date.UTC(year, number - 2, 1)).toISOString().slice(0, 7)

  // A group of its own, so nothing another spec spent is in its figures.
  const create = async (path: string, data: object) => {
    const response = await page.request.post(`/api/v1/${path}`, { data })
    expect(response.ok(), path).toBe(true)
    return (await response.json()) as { id: number }
  }
  const group = { name: 'Fake screen group', id: 0 }
  group.id = (await create('category-groups', { name: group.name, kind: 'expense' })).id
  const category = async (name: string) => ({
    name,
    id: (await create('categories', { group_id: group.id, name })).id,
  })
  const first = await category('Fake screen first')
  const second = await category('Fake screen second')
  const budget = async (body: object) => {
    const data = { ...body, period_months: 1, start_month: last, repeats: true }
    expect((await page.request.post('/api/v1/budgets', { data })).ok()).toBe(true)
  }
  await budget({ group_id: group.id, target_minor: 50000 })
  await budget({ category_id: first.id, target_minor: 2000 })

  await newAccount(page, 'Fake budget account')
  await importRows(page, 'Fake budget account', [
    `${month}-01,DEMO BUDGET PLAIN,-12.00`,
    `${month}-01,DEMO BUDGET SPLIT,-30.00`,
    `${month}-01,DEMO BUDGET LEFT OUT,-99.00`,
    `${last}-02,DEMO BUDGET BEFORE,-8.00`,
  ])
  const { transactions } = await get<{
    transactions: { id: number; raw_description: string }[]
  }>(page, 'transactions?q=DEMO+BUDGET')
  const id = (description: string) => {
    const found = transactions.find((t) => t.raw_description === description)
    if (!found) throw new Error(`no row ${description}`)
    return String(found.id)
  }
  const put = async (path: string, data: object) => {
    expect((await page.request.put(`/api/v1/transactions/${path}`, { data })).ok()).toBe(true)
  }
  for (const row of ['DEMO BUDGET PLAIN', 'DEMO BUDGET LEFT OUT', 'DEMO BUDGET BEFORE']) {
    await put(`${id(row)}/category`, { category_id: first.id })
  }
  await put(`${id('DEMO BUDGET SPLIT')}/splits`, {
    lines: [
      { category_id: first.id, amount_minor: -1000 },
      { category_id: second.id, amount_minor: -2000 },
    ],
  })
  await put(`${id('DEMO BUDGET LEFT OUT')}/excluded`, { excluded: true })

  const phone = await (
    await browser.newContext({
      ...devices['Pixel 7'],
      locale: 'en-US',
      storageState: STORAGE_STATE,
    })
  ).newPage()
  for (const [screen, nav] of [
    [page, 'Sidebar'],
    [phone, 'Tabs'],
  ] as const) {
    await screen.goto('/transactions')
    await screen
      .getByRole('navigation', { name: nav })
      .getByRole('link', { name: 'Budget' })
      .click()
    await expect(screen.getByRole('heading', { level: 1 })).toHaveText('Budget')
    await barsMatch(screen, month)
    await expect(screen.getByTestId('today').first()).toBeAttached()
    // €12 and the split's €10 line, over the €20 limit: the excluded row isn't in it.
    await expect(screen.getByRole('meter', { name: `${first.name} budget` })).toHaveAttribute(
      'aria-valuetext',
      /^€22\.00 spent of €20\.00, €2\.00 over/,
    )

    // Last month, in the address, without ticks; a reload keeps it.
    await screen.getByRole('button', { name: 'Previous month' }).click()
    await expect(screen).toHaveURL(new RegExp(`/budget\\?month=${last}$`))
    await barsMatch(screen, last)
    await expect(screen.getByTestId('today')).toHaveCount(0)
    await screen.reload()
    await expect(screen.getByLabel('Month', { exact: true })).toHaveValue(last)
    await screen.getByLabel('Month', { exact: true }).selectOption(month)
    await expect(screen).toHaveURL(/\/budget$/)

    // Sorted by risk: chosen once, it lasts through a reload and the month picker.
    const view = (label: string) => screen.getByRole('button', { name: label, exact: true })
    await expect(view('Nested bars')).toHaveAttribute('aria-pressed', 'true')
    await view('Sorted by risk').click()
    await sectionsMatch(screen, month)
    await screen.reload()
    await expect(view('Sorted by risk')).toHaveAttribute('aria-pressed', 'true')
    await screen.getByRole('button', { name: 'Previous month' }).click()
    await expect(screen).toHaveURL(new RegExp(`/budget\\?month=${last}$`))
    await sectionsMatch(screen, last)
    await screen.getByLabel('Month', { exact: true }).selectOption(month)
    await sectionsMatch(screen, month)
    if (nav === 'Tabs') expect(await smallTargets(screen)).toEqual([])
    await view('Nested bars').click()
    await expect(screen.getByRole('list', { name: 'Budget groups' })).toBeVisible()

    // A row opens its edit form, from anywhere on it: the bar lies under the name's target.
    await screen.getByRole('meter', { name: `${first.name} budget` }).click({ force: true })
    const dialog = screen.getByRole('dialog', { name: 'Budget' })
    await expect(dialog.getByLabel('Amount')).toHaveValue('20.00')
    await dialog.getByRole('button', { name: 'Close' }).click()
    await expect(dialog).toBeHidden()
    if (nav === 'Tabs') expect(await smallTargets(screen)).toEqual([])

    // A category's spent amount: its rows, the split one among them.
    await spent(screen, first.name).click()
    await expect(screen).toHaveURL(/\/transactions\?.*counted=true/)
    await expect(screen.getByRole('note')).toContainText('A split transaction')
    await expect(listed(screen, 'DEMO BUDGET PLAIN')).toBeVisible()
    await expect(listed(screen, 'DEMO BUDGET SPLIT')).toBeVisible()
    await expect(listed(screen, 'DEMO BUDGET LEFT OUT')).toHaveCount(0)
    await expect(listed(screen, 'DEMO BUDGET BEFORE')).toHaveCount(0)

    // A group's, from last month.
    await screen.goto(`/budget?month=${last}`)
    await spent(screen, group.name).click()
    await expect(
      screen.getByRole('button', { name: `Remove group filter: ${group.name}` }),
    ).toBeVisible()
    await expect(listed(screen, 'DEMO BUDGET BEFORE')).toBeVisible()
    await expect(listed(screen, 'DEMO BUDGET PLAIN')).toHaveCount(0)
  }
  await phone.context().close()
})
