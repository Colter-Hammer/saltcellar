import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createMemoryHistory, createRouter } from 'vue-router'
import SpendingView from './SpendingView.vue'

const donutChunk = vi.hoisted(() => ({ fail: false }))

vi.mock('vue', async (importOriginal) => {
  const actual = await importOriginal<typeof import('vue')>()
  return {
    ...actual,
    defineAsyncComponent: (source: Parameters<typeof actual.defineAsyncComponent>[0]) => {
      if (!donutChunk.fail) return actual.defineAsyncComponent(source)
      const options = typeof source === 'function' ? { loader: source } : source
      return actual.defineAsyncComponent({
        ...options,
        loader: () => Promise.reject(new Error('The donut chunk failed to load.')),
      })
    },
  }
})

vi.mock('vue-echarts', async () => {
  const { defineComponent, h } = await import('vue')
  return {
    default: defineComponent({
      name: 'VChartStub',
      props: {
        option: { type: Object, default: null },
        theme: { type: Object, default: null },
        autoresize: Boolean,
      },
      emits: ['click'],
      setup: () => () => h('div'),
    }),
  }
})

interface ChartOption {
  series: { data: { name: string; value: number }[] }[]
}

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
let categoriesMode: 'ok' | 'pending' | 'fail'

enableAutoUnmount(afterEach)

beforeEach(() => {
  // Still 2026 in UTC; already 2027 in the household's timezone.
  vi.useFakeTimers({ toFake: ['Date'], now: new Date('2026-12-31T12:00:00Z') })
  asked = []
  answer = report
  groups = []
  categoriesMode = 'ok'
  donutChunk.fail = false
  vi.stubGlobal('matchMedia', () => ({
    matches: false,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
  }))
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
        if (categoriesMode === 'pending') return new Promise<Response>(() => undefined)
        if (categoriesMode === 'fail') return Promise.reject(new TypeError('Failed to fetch'))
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
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const wrapper = mount(
    { template: '<RouterView />' },
    { global: { plugins: [router, [VueQueryPlugin, { queryClient }]] } },
  )
  await flushPromises()
  await vi.dynamicImportSettled()
  await flushPromises()
  return { router, wrapper, queryClient }
}

type Wrapper = Awaited<ReturnType<typeof open>>['wrapper']
const rows = (wrapper: Wrapper) => wrapper.findAll('li a').map((a) => a.text().replace(/\s+/g, ' '))
const total = (wrapper: Wrapper) => wrapper.get('section[aria-label="Total"]').text()
const chart = (wrapper: Wrapper) => wrapper.findComponent({ name: 'VChartStub' })
const slices = (wrapper: Wrapper) => {
  const option = chart(wrapper).props('option') as ChartOption
  return (option.series[0]?.data ?? []).map(({ name, value }) => [name, value])
}
interface StubVm {
  $emit: (event: 'click', payload: { dataIndex: number }) => void
}

function clickSlice(wrapper: Wrapper, dataIndex: number) {
  const vm = chart(wrapper).vm as unknown as StubVm
  vm.$emit('click', { dataIndex })
}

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

  it('feeds the donut the list’s positive rows, in order', async () => {
    const { wrapper } = await open('/reports/spending')
    expect(slices(wrapper)).toEqual([
      ['Food', 30000],
      ['Uncategorized', 10000],
    ])
    expect(wrapper.get('[data-testid="spending-donut-slot"]').classes()).toContain('h-56')
  })

  it('opens a slice’s row route when the donut slice is clicked', async () => {
    const group = await open('/reports/spending')
    const groupHref = group.wrapper.findAll('li a')[0]?.attributes('href')
    clickSlice(group.wrapper, 0)
    await flushPromises()
    expect(group.router.currentRoute.value.fullPath).toBe(groupHref)

    const uncategorized = await open('/reports/spending')
    const uncategorizedHref = uncategorized.wrapper.findAll('li a')[1]?.attributes('href')
    clickSlice(uncategorized.wrapper, 1)
    await flushPromises()
    expect(uncategorized.router.currentRoute.value.fullPath).toBe(uncategorizedHref)
  })

  it('shows no donut inside an open group', async () => {
    const { wrapper } = await open('/reports/spending?group=1')
    expect(wrapper.findComponent({ name: 'VChartStub' }).exists()).toBe(false)
    expect(wrapper.find('[data-testid="spending-donut-slot"]').exists()).toBe(false)
    expect(wrapper.text()).not.toContain('Anything with net money in has no slice.')
  })

  it('shows no donut, reserved space or refund line without a positive slice', async () => {
    answer = {
      groups: [{ group_id: 2, name: 'Fun', spent_minor: -2000, categories: [] }],
      uncategorized_minor: null,
      total_minor: -2000,
    }
    const negative = await open('/reports/spending')
    expect(rows(negative.wrapper)).toEqual(['Fun−$20.00Net money in'])
    expect(negative.wrapper.findComponent({ name: 'VChartStub' }).exists()).toBe(false)
    expect(negative.wrapper.find('[data-testid="spending-donut-slot"]').exists()).toBe(false)
    expect(negative.wrapper.text()).not.toContain('Anything with net money in has no slice.')

    answer = { groups: [], uncategorized_minor: null, total_minor: 0 }
    const empty = await open('/reports/spending')
    expect(empty.wrapper.text()).toContain('No spending in this period.')
    expect(empty.wrapper.findComponent({ name: 'VChartStub' }).exists()).toBe(false)
    expect(empty.wrapper.find('[data-testid="spending-donut-slot"]').exists()).toBe(false)
    expect(empty.wrapper.text()).not.toContain('Anything with net money in has no slice.')
  })

  it('shows the refund line only when a row has net money in', async () => {
    const mixed = await open('/reports/spending')
    const line = mixed.wrapper
      .findAll('p')
      .find((p) => p.text() === 'Anything with net money in has no slice.')
    expect(line).toBeDefined()
    expect(line?.classes()).toEqual(expect.arrayContaining(['text-sm', 'text-muted-foreground']))
    expect(mixed.wrapper.get('[aria-hidden="true"]').text()).not.toContain(
      'Anything with net money in has no slice.',
    )

    answer = {
      groups: [{ group_id: 1, name: 'Food', spent_minor: 30000, categories: [] }],
      uncategorized_minor: 10000,
      total_minor: 40000,
    }
    const positive = await open('/reports/spending')
    expect(positive.wrapper.findComponent({ name: 'VChartStub' }).exists()).toBe(true)
    expect(positive.wrapper.text()).not.toContain('Anything with net money in has no slice.')
  })

  it('keeps the donut when a background refetch of categories fails', async () => {
    const { wrapper, queryClient } = await open('/reports/spending')
    expect(chart(wrapper).exists()).toBe(true)
    categoriesMode = 'fail'
    await queryClient.refetchQueries({ queryKey: ['categories'] }).catch(() => undefined)
    await flushPromises()
    expect(queryClient.getQueryState(['categories'])?.status).toBe('error')
    expect(chart(wrapper).exists()).toBe(true)
    expect(wrapper.find('[data-testid="spending-donut-slot"]').exists()).toBe(true)
  })

  it('shows the list while categories are pending and when they fail', async () => {
    categoriesMode = 'pending'
    const pending = await open('/reports/spending')
    expect(rows(pending.wrapper)).toEqual([
      'Food$300.0075%',
      'Uncategorized$100.0025%',
      'Fun−$20.00Net money in',
    ])
    expect(pending.wrapper.get('[data-testid="spending-donut-slot"]').classes()).toContain('h-56')
    expect(pending.wrapper.findComponent({ name: 'VChartStub' }).exists()).toBe(false)

    categoriesMode = 'fail'
    const failed = await open('/reports/spending')
    expect(rows(failed.wrapper)).toEqual([
      'Food$300.0075%',
      'Uncategorized$100.0025%',
      'Fun−$20.00Net money in',
    ])
    expect(failed.wrapper.find('[data-testid="spending-donut-slot"]').exists()).toBe(false)
    expect(failed.wrapper.findComponent({ name: 'VChartStub' }).exists()).toBe(false)
  })

  it('hides the donut slot when its chunk fails to load', async () => {
    donutChunk.fail = true
    const { wrapper } = await open('/reports/spending')
    expect(rows(wrapper)).toEqual([
      'Food$300.0075%',
      'Uncategorized$100.0025%',
      'Fun−$20.00Net money in',
    ])
    expect(wrapper.find('[data-testid="spending-donut-slot"]').exists()).toBe(false)
    expect(wrapper.findComponent({ name: 'VChartStub' }).exists()).toBe(false)
  })
})
