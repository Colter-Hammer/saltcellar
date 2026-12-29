import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { DOMWrapper, enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createMemoryHistory, createRouter } from 'vue-router'
import type { Budget } from '@/api/budgets'
import BudgetView from './BudgetView.vue'

const progress = (spent: number, target: number, extra = {}) => ({
  window: { first: '2027-03', last: '2027-03' },
  target_minor: target,
  spent_minor: spent,
  elapsed_share: 10 / 31,
  status: 'on_track',
  color: 'accent',
  ...extra,
})

const actuals = (month: string) => ({
  month,
  groups: [
    {
      group_id: 1,
      name: 'Food',
      icon: null,
      hidden: false,
      month_spent_minor: 45000,
      budget: { budget_id: 1, period_months: 1, progress: progress(45000, 60000) },
      categories: [
        {
          category_id: 7,
          name: 'Groceries',
          hidden: false,
          budget: {
            budget_id: 2,
            period_months: 1,
            progress: progress(41200, 40000, { status: 'over', color: 'over' }),
          },
        },
        {
          category_id: 8,
          name: 'Water',
          hidden: true,
          budget: {
            budget_id: 3,
            period_months: 3,
            progress: progress(2000, 9000, { window: { first: '2027-02', last: '2027-04' } }),
          },
        },
      ],
    },
    {
      group_id: 2,
      name: 'Fun',
      icon: null,
      hidden: false,
      month_spent_minor: 700,
      budget: null,
      categories: [],
    },
  ],
  total: progress(45000, 60000),
  not_budgeted_minor: 700,
  multi_month_minor: 0,
  uncategorized_minor: 1234,
})

const budget = (id: number, extra: Partial<Budget> = {}): Budget => ({
  id,
  category_id: null,
  group_id: 1,
  period_months: 1,
  start_month: '2027-01',
  repeats: true,
  archived_month: null,
  targets: [{ window_start: '2027-01', target_minor: 60000 }],
  overrides: [],
  ...extra,
})

let budgets: Budget[]
let answer: (month: string) => unknown
let asked: string[]
let failing: boolean

enableAutoUnmount(afterEach)

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['Date'], now: new Date('2027-03-10T12:00:00Z') })
  budgets = [
    budget(1),
    budget(2, { category_id: 7 }),
    budget(3, { category_id: 8, period_months: 3 }),
  ]
  answer = actuals
  asked = []
  failing = false
  vi.stubGlobal(
    'fetch',
    vi.fn((request: Request) => {
      const { pathname, searchParams } = new URL(request.url)
      const month = searchParams.get('month') ?? ''
      if (pathname === '/api/v1/budgets/actuals') asked.push(month)
      const body =
        pathname === '/api/v1/budgets/actuals'
          ? answer(month)
          : pathname === '/api/v1/budgets'
            ? { month: '2027-03', budgets, cap_warnings: [] }
            : pathname === '/api/v1/categories'
              ? { groups: [] }
              : pathname === '/api/v1/household'
                ? { currency: 'USD', timezone: 'UTC' }
                : { display_locale: 'en-US', week_start: null }
      if (failing && pathname === '/api/v1/budgets') {
        const error = { code: 'internal', message: 'Something went wrong.' }
        return Promise.resolve(Response.json({ error }, { status: 500 }))
      }
      return Promise.resolve(Response.json(body))
    }),
  )
})

afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllGlobals()
  localStorage.clear()
})

async function show(path = '/budget') {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/budget', component: BudgetView },
      { path: '/transactions', component: { template: '<p />' } },
    ],
  })
  await router.push(path)
  const view = mount(BudgetView, {
    global: {
      plugins: [
        router,
        [
          VueQueryPlugin,
          { queryClient: new QueryClient({ defaultOptions: { queries: { retry: false } } }) },
        ],
      ],
    },
    attachTo: document.body,
  })
  await flushPromises()
  await flushPromises()
  return { view, router }
}

const meter = (view: Awaited<ReturnType<typeof show>>['view'], name: string) =>
  view.get(`[role="meter"][aria-label="${name} budget"]`)

describe('the Budget screen', () => {
  it('shows each bar with the API’s figures and says them in words', async () => {
    const { view } = await show()
    expect(asked).toEqual(['2027-03'])
    expect(meter(view, 'Food').attributes('aria-valuetext')).toBe(
      '$450.00 spent of $600.00, On track, 32% of the time has passed',
    )
    expect(meter(view, 'Groceries').attributes('aria-valuetext')).toContain('$12.00 over')
    expect(meter(view, 'Month total').attributes('aria-valuenow')).toBe('45000')
    expect(view.text()).toContain('$12.00 over')
    expect(view.text()).toContain('Every 3 months · Feb')
    expect(view.text()).toContain('Hidden')
    // A group with no budget of its own or in it isn't listed.
    expect(view.text()).not.toContain('Fun')
    const others = view.get('[aria-label="Other spending"]').findAll('li')
    expect(others.map((li) => li.text())).toEqual(['Uncategorized$12.34', 'Not budgeted$7.00'])
  })

  it('links each spent amount to what adds up to it', async () => {
    const { view } = await show()
    const href = (name: string) => view.get(`a[aria-label$="${name}: show transactions"]`)
    expect(href('on Food').attributes('href')).toBe(
      '/transactions?group=1&except=8&from=2027-03-01&to=2027-03-31&counted=true',
    )
    expect(href('on Water').attributes('href')).toBe(
      '/transactions?category=8&from=2027-02-01&to=2027-04-30&counted=true',
    )
    expect(href('Uncategorized').attributes('href')).toContain('category=uncategorized')
  })

  it('keeps the month in the address, with today ticks only in the current one', async () => {
    const { view, router } = await show()
    expect(view.findAll('[data-testid="today"]').length).toBe(4)

    await view.get('button[aria-label="Previous month"]').trigger('click')
    await flushPromises()
    expect(router.currentRoute.value.query).toEqual({ month: '2027-02' })
    await flushPromises()
    expect(asked.at(-1)).toBe('2027-02')
    expect(view.findAll('[data-testid="today"]')).toHaveLength(0)

    await view.get('select[aria-label="Month"]').setValue('2027-03')
    await flushPromises()
    expect(router.currentRoute.value.query).toEqual({})
  })

  it('opens the edit form from a row’s name, but not a removed budget’s', async () => {
    budgets = [budget(1), budget(2, { category_id: 7, archived_month: '2027-03' })]
    const { view } = await show()
    expect(view.findAll('button').map((b) => b.text())).not.toContain('Groceries')
    expect(view.text()).toContain('Removed')
    const food = view.findAll('button').find((b) => b.text() === 'Food')
    await food?.trigger('click')
    await flushPromises()
    const dialog = new DOMWrapper(document.body).get('[role="dialog"]')
    expect((dialog.get('#budget-amount').element as HTMLInputElement).value).toBe('600.00')
  })

  it('leads to the first budget when there is none', async () => {
    budgets = []
    answer = (month) => ({ ...actuals(month), groups: [], total: null })
    const { view } = await show()
    expect(view.text()).toContain('No budgets yet.')
    expect(view.find('[aria-label="Month total"]').exists()).toBe(false)
    const first = view.findAll('button').find((b) => b.text() === 'Set your first budget')
    await first?.trigger('click')
    await flushPromises()
    expect(new DOMWrapper(document.body).find('[role="dialog"]').exists()).toBe(true)
  })

  it('says a one-time budget over several months is one', async () => {
    budgets = [budget(1), budget(3, { category_id: 8, period_months: 3, repeats: false })]
    const { view } = await show()
    expect(view.text()).toContain('3 months, once · Feb')
  })

  it('claims nothing about budgets it couldn’t load', async () => {
    failing = true
    answer = (month) => ({ ...actuals(month), groups: [], total: null })
    const { view } = await show()
    expect(view.get('[role="alert"]').text()).not.toBe('')
    expect(view.text()).not.toContain('No budgets yet.')
  })

  it('says a past month without budgets has none', async () => {
    answer = (month) => ({ ...actuals(month), groups: [], total: null })
    const { view } = await show('/budget?month=2026-01')
    expect(view.text()).toContain('No budgets in Jan 2026.')
  })

  const press = async (view: Awaited<ReturnType<typeof show>>['view'], label: string) => {
    await view
      .findAll('[aria-label="View"] button')
      .find((b) => b.text() === label)
      ?.trigger('click')
    await flushPromises()
  }
  const metersIn = (view: Awaited<ReturnType<typeof show>>['view'], section: string) =>
    view
      .findAll(`section[aria-label="${section}"] [role="meter"]`)
      .map((m) => m.attributes('aria-label'))

  it('sorts by risk: group bars on top, then each category budget under its status', async () => {
    const { view } = await show()
    const all = () =>
      view
        .findAll('[role="meter"]')
        .map((m) => m.attributes('aria-label'))
        .sort()
    const nested = all()

    await press(view, 'Sorted by risk')
    expect(all()).toEqual(nested)
    expect(metersIn(view, 'Group budgets')).toEqual(['Food budget'])
    expect(metersIn(view, 'Over')).toEqual(['Groceries budget'])
    expect(metersIn(view, 'On track')).toEqual(['Water budget'])
    expect(view.find('section[aria-label="Ahead of pace"]').exists()).toBe(false)
    expect(view.get('section[aria-label="On track"]').text()).toContain('Food')
    expect(view.text()).toContain('Every 3 months · Feb')
  })

  it('remembers the view, and keeps it through the month picker', async () => {
    const first = await show()
    await press(first.view, 'Sorted by risk')
    first.view.unmount()

    const { view } = await show()
    expect(view.find('section[aria-label="Over"]').exists()).toBe(true)
    await view.get('button[aria-label="Previous month"]').trigger('click')
    await flushPromises()
    await flushPromises()
    expect(asked.at(-1)).toBe('2027-02')
    expect(view.find('section[aria-label="Over"]').exists()).toBe(true)

    await press(view, 'Nested bars')
    expect(view.find('[aria-label="Budget groups"]').exists()).toBe(true)
  })

  it('opens the edit form from a row sorted by risk', async () => {
    const own = { window_start: '2027-01', target_minor: 40000 }
    budgets = [budget(1), budget(2, { category_id: 7, targets: [own] })]
    localStorage.setItem('saltcellar.budget-view', 'risk')
    const { view } = await show()
    await view
      .findAll('button')
      .find((b) => b.text() === 'Groceries')
      ?.trigger('click')
    await flushPromises()
    const dialog = new DOMWrapper(document.body).get('[role="dialog"]')
    expect((dialog.get('#budget-amount').element as HTMLInputElement).value).toBe('400.00')
  })

  it('follows a row a save moved to another section', async () => {
    localStorage.setItem('saltcellar.budget-view', 'risk')
    const { view } = await show()
    const groceries = () => view.findAll('button').find((b) => b.text() === 'Groceries')
    const button = groceries()?.element as HTMLButtonElement
    button.focus()
    await groceries()?.trigger('click')
    await flushPromises()

    answer = (month) => {
      const next = actuals(month)
      const row = next.groups[0]?.categories[0]
      if (row) row.budget.progress = progress(41200, 50000)
      return next
    }
    const dialog = () => new DOMWrapper(document.body).find('[role="dialog"]')
    await dialog().get('#budget-amount').setValue('500')
    await dialog().get('input[value="from_now_on"]').setValue()
    await dialog().get('form').trigger('submit')
    await vi.waitFor(() => {
      expect(dialog().exists()).toBe(false)
      expect(metersIn(view, 'On track')).toContain('Groceries budget')
      expect(document.activeElement).toBe(groceries()?.element)
    })
    expect(document.activeElement).not.toBe(button)
  })

  it('opens no form for a removed budget sorted by risk', async () => {
    budgets = [budget(1), budget(2, { category_id: 7, archived_month: '2027-03' })]
    localStorage.setItem('saltcellar.budget-view', 'risk')
    const { view } = await show()
    expect(view.findAll('button').map((b) => b.text())).not.toContain('Groceries')
    expect(view.get('section[aria-label="Over"]').text()).toContain('Removed')
  })
})
