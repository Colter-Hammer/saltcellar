// The Spending report on a desktop and a phone: its rows against the API's figures, a net refund
// among them, and the way from a group through its category to the transactions. The groups and
// rows are its own, beside whatever the specs before it spent.
import { devices, expect, test, type Page } from '@playwright/test'
import { money } from './app.js'
import { STORAGE_STATE } from './login-state.js'
import { smallTargets } from './look.js'
import { importRows, newAccount } from './review-rows.js'

test.use({ locale: 'en-US' })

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

/** The colour of the donut canvas at a page point. */
async function samplePixel(page: Page, point: { x: number; y: number }): Promise<number[]> {
  return page.evaluate(({ x, y }) => {
    const canvas = document.querySelector('[data-testid="spending-donut"] canvas')
    if (!(canvas instanceof HTMLCanvasElement)) throw new Error('no donut canvas')
    const context = canvas.getContext('2d')
    if (context === null) throw new Error('no canvas context')
    const rect = canvas.getBoundingClientRect()
    const px = Math.floor((x - rect.left) * (canvas.width / rect.width))
    const py = Math.floor((y - rect.top) * (canvas.height / rect.height))
    return [...context.getImageData(px, py, 1, 1).data]
  }, point)
}

/** Records each distinct main-frame path change through the History API. */
async function recordPathChanges(page: Page): Promise<void> {
  await page.evaluate(() => {
    const changes: string[] = []
    let last = location.pathname + location.search
    ;(window as unknown as { __pathChanges: string[] }).__pathChanges = changes
    const record = () => {
      const path = location.pathname + location.search
      if (path !== last) {
        last = path
        changes.push(path)
      }
    }
    const push = history.pushState.bind(history)
    history.pushState = (data: unknown, unused: string, url?: string | URL | null) => {
      push(data, unused, url)
      record()
    }
    const replace = history.replaceState.bind(history)
    history.replaceState = (data: unknown, unused: string, url?: string | URL | null) => {
      replace(data, unused, url)
      record()
    }
  })
}

async function pathChanges(page: Page): Promise<string[]> {
  return page.evaluate(() => (window as unknown as { __pathChanges: string[] }).__pathChanges)
}

function currentPath(page: Page): string {
  const current = new URL(page.url())
  return current.pathname + current.search
}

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
  const bigger = await group('Fake bigger group', 'Fake bigger category')
  const refunds = await group('Fake refund group', 'Fake refund category')

  await newAccount(page, 'Fake report account')
  await importRows(page, 'Fake report account', [
    `${month}-01,DEMO REPORT NOW,-12.00`,
    `${monthsAgo(2)}-02,DEMO REPORT EARLIER,-30.00`,
    `${monthsAgo(3)}-02,DEMO REPORT TOO OLD,-99.00`,
    `${month}-01,DEMO REPORT REFUND,45.00`,
    `${month}-01,DEMO REPORT BIGGER,-50.00`,
  ])
  const { transactions } = await get<{
    transactions: { id: number; raw_description: string }[]
  }>(page, 'transactions?q=DEMO+REPORT')
  const categoryFor: Record<string, number> = {
    'DEMO REPORT REFUND': refunds.categoryId,
    'DEMO REPORT BIGGER': bigger.categoryId,
  }
  for (const { id, raw_description } of transactions) {
    const categoryId = categoryFor[raw_description] ?? food.categoryId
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
  const slices = [
    ...report.groups.map(({ name, spent_minor }) => ({ name, minor: spent_minor })),
    ...(report.uncategorized_minor == null
      ? []
      : [{ name: 'Uncategorized', minor: report.uncategorized_minor }]),
  ]
    .filter(({ minor }) => minor > 0)
    .sort((a, b) => b.minor - a.minor)
  const total = slices.reduce((sum, { minor }) => sum + minor, 0)
  const biggest = slices[0]
  if (biggest === undefined || total === 0) throw new Error('no slice to click')
  const minAngle = (3 * Math.PI) / 180
  const rawAngles = slices.map(({ minor }) => (minor / total) * Math.PI * 2)
  const tiny = rawAngles.map((radians) => radians < minAngle)
  const tinyCount = tiny.filter((isTiny) => isTiny).length
  const normalTotal = slices.reduce(
    (sum, { minor }, index) => sum + (tiny[index] === true ? 0 : minor),
    0,
  )
  const biggestAngle =
    tiny[0] === true
      ? minAngle
      : (biggest.minor / normalTotal) * (Math.PI * 2 - tinyCount * minAngle)
  const angle = -Math.PI / 2 + biggestAngle / 2

  for (const [screen, isPhone] of [
    [page, false],
    [phone, true],
  ] as const) {
    await screen.emulateMedia({ reducedMotion: 'reduce', colorScheme: 'light' })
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
    await expect(total).toContainText(money(report.total_minor))
    const groups = screen.getByRole('list', { name: 'Spending by group' })
    await expect(groups.getByRole('listitem')).toHaveCount(
      report.groups.length + (report.uncategorized_minor === null ? 0 : 1),
    )
    for (const { name, spent_minor } of report.groups) {
      await expect(groups.getByRole('link', { name: new RegExp(name) })).toContainText(
        money(spent_minor),
      )
    }
    await expect(groups.getByRole('link', { name: new RegExp(refunds.name) })).toContainText(
      `${money(-4500)}Net money in`,
    )
    await expect(screen.getByText('Anything with net money in has no slice.')).toBeVisible()
    const firstRow = groups.getByRole('listitem').first()
    await expect(firstRow).toContainText(biggest.name)
    const rowHref = await firstRow.getByRole('link').getAttribute('href')
    if (rowHref === null) throw new Error('the clicked group row has no link')
    const canvas = screen.getByTestId('spending-donut').locator('canvas')
    await expect(canvas).toBeVisible()
    const box = await canvas.boundingBox()
    if (box === null) throw new Error('the donut canvas has no box')
    const radius = Math.min(box.width, box.height) * 0.375
    const point = {
      x: box.x + box.width / 2 + Math.cos(angle) * radius,
      y: box.y + box.height / 2 + Math.sin(angle) * radius,
    }
    await expect(screen.locator('html')).not.toHaveClass(/\bdark\b/)
    await expect.poll(async () => (await samplePixel(screen, point))[3] ?? 0).toBeGreaterThan(0)
    const lightPixel = await samplePixel(screen, point)
    await screen.emulateMedia({ colorScheme: 'dark', reducedMotion: 'reduce' })
    await expect(screen.locator('html')).toHaveClass(/\bdark\b/)
    await expect
      .poll(async () => {
        const pixel = await samplePixel(screen, point)
        return pixel[3] !== 0 && pixel.join(',') !== lightPixel.join(',')
      })
      .toBe(true)
    await recordPathChanges(screen)
    if (isPhone) await screen.touchscreen.tap(point.x, point.y)
    else await screen.mouse.click(point.x, point.y)
    await expect.poll(() => currentPath(screen)).toBe(rowHref)
    if (rowHref.startsWith('/reports/spending')) {
      await expect(screen.getByRole('link', { name: 'All groups' })).toBeVisible()
    } else {
      await expect(screen.getByRole('heading', { level: 1 })).toHaveText('Transactions')
    }
    await screen.evaluate(
      () =>
        new Promise<void>((resolve) => {
          requestAnimationFrame(() => {
            requestAnimationFrame(() => {
              resolve()
            })
          })
        }),
    )
    await expect.poll(() => currentPath(screen)).toBe(rowHref)
    expect(await pathChanges(screen)).toEqual([rowHref])
    await screen.goBack()
    await expect(screen).toHaveURL(/\/reports\/spending\?period=last_3_months$/)
    await expect(groups).toBeVisible()
    await expect(screen.getByTestId('spending-donut')).toBeVisible()
    if (isPhone) expect(await smallTargets(screen)).toEqual([])

    await groups.getByRole('link', { name: new RegExp(food.name) }).click()
    await expect(screen).toHaveURL(/period=last_3_months&group=\d+$/)
    await expect(total).toContainText(money(4200))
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
