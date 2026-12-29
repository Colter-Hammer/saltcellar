import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createMemoryHistory, createRouter } from 'vue-router'
import SpendingView from './SpendingView.vue'

const report = {
  groups: [
    {
      group_id: 1,
      name: 'Food',
      spent_minor: 30000,
      categories: [
        { category_id: 7, name: 'Groceries', spent_minor: 20000 },
        { category_id: 8, name: 'Dining', spent_minor: 10000 },
      ],
    },
    {
      group_id: 2,
      name: 'Fun',
      spent_minor: -2000,
      categories: [{ category_id: 9, name: 'Games', spent_minor: -2000 }],
    },
  ],
  uncategorized_minor: 10000,
  total_minor: 38000,
}

let asked: string[]
let answer: unknown
let groups: unknown[]

enableAutoUnmount(afterEach)

beforeEach(() => {
  // Still 2026 in UTC; already 2027 in the household's timezone.
  vi.useFakeTimers({ toFake: ['Date'], now: new Date('2026-12-31T12:00:00Z') })
  asked = []
  answer = report
  groups = []
  vi.stubGlobal(
    'fetch',
    vi.fn((request: Request) => {
      const url = new URL(request.url)
      if (url.pathname === '/api/v1/reports/spending') {
        asked.push(url.search)
        return Promise.resolve(Response.json(answer))
      }
      if (url.pathname === '/api/v1/household') {
        return Promise.resolve(Response.json({ currency: 'USD', timezone: 'Pacific/Auckland' }))
      }
      if (url.pathname === '/api/v1/categories') {
        return Promise.resolve(Response.json({ groups }))
      }
      return Promise.resolve(Response.json({ locale: 'en-US', week_start: null, palette: null }))
    }),
  )
})

afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

async function open(path: string) {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/reports/spending', component: SpendingView },
      { path: '/transactions', component: { template: '<div />' } },
    ],
  })
  await router.push(path)
  const queryClient = new QueryClient()
  const wrapper = mount(
    { template: '<RouterView />' },
    { global: { plugins: [router, [VueQueryPlugin, { queryClient }]] } },
  )
  await flushPromises()
  return { router, wrapper }
}

type Wrapper = Awaited<ReturnType<typeof open>>['wrapper']
const rows = (wrapper: Wrapper) => wrapper.findAll('li a').map((a) => a.text().replace(/\s+/g, ' '))
const total = (wrapper: Wrapper) => wrapper.get('section[aria-label="Total"]').text()

describe('the Spending report', () => {
  it('ranks the groups and Uncategorized for this month in the household’s timezone', async () => {
    const { wrapper } = await open('/reports/spending')
    expect(asked).toEqual(['?from=2027-01-01&to=2027-01-31'])
    expect(total(wrapper)).toContain('$380.00')
    expect(rows(wrapper)).toEqual([
      'Food$300.0075%',
      'Uncategorized$100.0025%',
      'Fun−$20.00Net money in',
    ])
  })

  it('opens a group’s categories, and a category’s transactions', async () => {
    const { router, wrapper } = await open('/reports/spending?period=last_3_months')
    await wrapper.get('li a').trigger('click')
    await flushPromises()
    expect(router.currentRoute.value.fullPath).toBe(
      '/reports/spending?period=last_3_months&group=1',
    )
    expect(total(wrapper)).toContain('Food')
    expect(total(wrapper)).toContain('$300.00')
    expect(rows(wrapper)).toEqual(['Groceries$200.0067%', 'Dining$100.0033%'])
    expect(wrapper.get('li a').attributes('href')).toBe(
      '/transactions?category=7&from=2026-11-01&to=2027-01-31&counted=true',
    )
    const back = wrapper.findAll('a').find((a) => a.text() === 'All groups')
    expect(back?.attributes('href')).toBe('/reports/spending?period=last_3_months')
  })

  it('links Uncategorized straight to its transactions', async () => {
    const { wrapper } = await open('/reports/spending?period=last_month')
    expect(wrapper.findAll('li a')[1]?.attributes('href')).toBe(
      '/transactions?category=uncategorized&from=2026-12-01&to=2026-12-31&counted=true',
    )
  })

  it('keeps the period picked in the address, custom days starting from the shown ones', async () => {
    const { router, wrapper } = await open('/reports/spending?group=1')
    await wrapper.get('select').setValue('this_year')
    await flushPromises()
    expect(router.currentRoute.value.query).toEqual({ period: 'this_year', group: '1' })
    await wrapper.get('select').setValue('custom')
    await flushPromises()
    expect(router.currentRoute.value.query).toEqual({
      period: 'custom',
      from: '2027-01-01',
      to: '2027-01-31',
      group: '1',
    })
    const [from] = wrapper.findAll('input[type="date"]')
    await from?.setValue('2027-01-15')
    await flushPromises()
    expect(asked.at(-1)).toBe('?from=2027-01-15&to=2027-01-31')
  })

  it('asks for nothing while the custom days are the wrong way round or missing', async () => {
    const { wrapper } = await open('/reports/spending?period=custom&from=2027-02-01&to=2027-01-01')
    expect(wrapper.text()).toContain('The first day has to be on or before the last.')
    const missing = await open('/reports/spending?period=custom')
    expect(missing.wrapper.text()).toContain('Pick the first and the last day.')
    expect(asked).toEqual([])
  })

  it('leaves a custom day as it is while its year is half typed', async () => {
    const { router, wrapper } = await open(
      '/reports/spending?period=custom&from=2026-12-01&to=2027-01-31',
    )
    const from = wrapper.get<HTMLInputElement>('input[type="date"]')
    await from.setValue('0002-03-15')
    await flushPromises()
    expect(router.currentRoute.value.query.from).toBe('2026-12-01')
    expect(from.element.value).toBe('0002-03-15')
    await from.setValue('2025-03-15')
    await flushPromises()
    expect(router.currentRoute.value.query.from).toBe('2025-03-15')
  })

  it('keeps an open group’s name when the period has nothing in it', async () => {
    groups = [{ id: 5, name: 'Pets', categories: [] }]
    const { wrapper } = await open('/reports/spending?group=5')
    expect(total(wrapper)).toContain('Pets')
    expect(total(wrapper)).not.toContain('Total spent')
  })

  it('says when there’s nothing, in the period or in the group', async () => {
    const gone = await open('/reports/spending?group=5')
    expect(gone.wrapper.text()).toContain('No spending in this group.')
    expect(total(gone.wrapper)).toContain('$0.00')
    expect(total(gone.wrapper)).toContain('This group')
    answer = { groups: [], uncategorized_minor: null, total_minor: 0 }
    const empty = await open('/reports/spending')
    expect(empty.wrapper.text()).toContain('No spending in this period.')
  })
})
