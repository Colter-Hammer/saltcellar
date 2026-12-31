import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { type DOMWrapper, enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { Component } from 'vue'
import { createMemoryHistory, createRouter } from 'vue-router'
import type { CashFlowMonth } from '@/api/reports'
import { formatMoney } from '@/lib/format'
import CashFlowView from './CashFlowView.vue'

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
      setup: () => () => h('div'),
    }),
  }
})

interface ChartOption {
  series: { name: string; data: number[] }[]
}

function month(month: string, overrides: Partial<CashFlowMonth> = {}): CashFlowMonth {
  return {
    month,
    income_minor: 0,
    spending_minor: 0,
    saved_minor: 0,
    left_over_minor: 0,
    income_categories: [],
    spending_groups: [],
    uncategorized_minor: null,
    ...overrides,
  }
}

const report = {
  months: [
    month('2026-08'),
    month('2026-09'),
    month('2026-10'),
    month('2026-11'),
    month('2026-12', {
      income_minor: 500000,
      spending_minor: 120000,
      saved_minor: 50000,
      left_over_minor: 330000,
      income_categories: [
        { category_id: 10, group_id: 1, name: 'Fake salary', amount_minor: 500000 },
      ],
      spending_groups: [{ group_id: 20, name: 'Fake home', spent_minor: 120000, categories: [] }],
      uncategorized_minor: 0,
    }),
    month('2027-01', {
      income_minor: 100000,
      spending_minor: 300000,
      saved_minor: -50000,
      left_over_minor: -150000,
      income_categories: [
        { category_id: 11, group_id: 1, name: 'Fake wage', amount_minor: 60000 },
        { category_id: 12, group_id: 1, name: 'Fake bonus', amount_minor: 40000 },
      ],
      spending_groups: [
        { group_id: 20, name: 'Fake group', spent_minor: 250000, categories: [] },
        { group_id: 21, name: 'Fake refund', spent_minor: -20000, categories: [] },
      ],
      uncategorized_minor: 70000,
    }),
  ],
}

let asked: string[]
let answer: unknown
let reportMode: 'ok' | 'pending' | 'fail'

enableAutoUnmount(afterEach)

beforeEach(() => {
  // Still 2026 in UTC; already 2027 in the household's timezone.
  vi.useFakeTimers({ toFake: ['Date'], now: new Date('2026-12-31T12:00:00Z') })
  asked = []
  answer = report
  reportMode = 'ok'
  vi.stubGlobal('matchMedia', () => ({
    matches: false,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
  }))
  vi.stubGlobal(
    'fetch',
    vi.fn((request: Request) => {
      const url = new URL(request.url)
      if (url.pathname === '/api/v1/reports/cash-flow') {
        asked.push(url.search)
        if (reportMode === 'pending') return new Promise<Response>(() => undefined)
        if (reportMode === 'fail') {
          return Promise.resolve(
            Response.json(
              { error: { code: 'boom', message: 'The report broke.' } },
              { status: 500 },
            ),
          )
        }
        return Promise.resolve(Response.json(answer))
      }
      if (url.pathname === '/api/v1/household') {
        return Promise.resolve(Response.json({ currency: 'USD', timezone: 'Pacific/Auckland' }))
      }
      return Promise.resolve(
        Response.json({
          username: 'sam',
          display_name: 'Sam',
          display_locale: 'en-US',
          week_start: null,
          palette: null,
        }),
      )
    }),
  )
})

afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

async function open(path: string, view: Component = CashFlowView) {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/reports/cash-flow', component: view },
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

const flat = (text: string) => text.replace(/\s+/g, ' ').trim()
const chart = (wrapper: Wrapper) => wrapper.findComponent({ name: 'VChartStub' })

const monthRows = (wrapper: Wrapper) =>
  wrapper.findAll('tbody tr').filter((tr) => tr.find('th[scope="row"]').exists())
type Row = ReturnType<typeof monthRows>[number]

const headings = (wrapper: Wrapper) => monthRows(wrapper).map((row) => flat(row.get('th').text()))

function rowFor(wrapper: Wrapper, heading: string): Row {
  const row = monthRows(wrapper).find((candidate) => flat(candidate.get('th').text()) === heading)
  if (row === undefined) throw new Error(`no row for ${heading}`)
  return row
}

const amounts = (row: Row) => row.findAll('td').map((td) => td.get('.tabular-nums').text())
const labelledCells = (row: Row) =>
  row.findAll('td').map((td) => [
    td
      .findAll('span')
      .find((span) => span.classes().includes('lg:hidden'))
      ?.text(),
    td.get('.tabular-nums').text(),
  ])
const rowsOf = (element: DOMWrapper<Element>) =>
  element.findAll('li').map((li) => [flat(li.get('span').text()), li.get('.tabular-nums').text()])

describe('the Cash flow report', () => {
  it('hands the chart the same values the table shows for every month and column', async () => {
    const { wrapper } = await open('/reports/cash-flow')
    expect(wrapper.get('[data-testid="cash-flow-chart-slot"]').classes()).toContain('h-64')
    const drawn = chart(wrapper).props('option') as ChartOption
    const series = new Map(drawn.series.map((item) => [item.name, item.data]))
    const rows = [...monthRows(wrapper)].reverse()
    expect(rows).toHaveLength(report.months.length)
    const chartAmounts = rows.map((_, index) =>
      ['Income', 'Spending', 'Saved', 'Left over'].map((name) => {
        const value = series.get(name)?.[index]
        if (value === undefined) throw new Error(`no ${name} for row ${String(index)}`)
        return formatMoney(value, { currency: 'USD', locale: 'en-US' })
      }),
    )
    expect(rows.map(amounts)).toEqual(chartAmounts)
  })

  it('opens on the last 6 months with a clean address, and This month replaces the history', async () => {
    const { router, wrapper } = await open('/reports/cash-flow')
    expect(asked).toEqual(['?from=2026-08-01&to=2027-01-31'])
    expect(router.currentRoute.value.fullPath).toBe('/reports/cash-flow')
    const replace = vi.spyOn(router, 'replace')
    const push = vi.spyOn(router, 'push')
    await wrapper.get('select').setValue('this_month')
    await flushPromises()
    expect(replace).toHaveBeenCalledTimes(1)
    expect(replace).toHaveBeenCalledWith({
      path: '/reports/cash-flow',
      query: { period: 'this_month' },
    })
    expect(push).not.toHaveBeenCalled()
    expect(router.currentRoute.value.fullPath).toBe('/reports/cash-flow?period=this_month')
    expect(asked.at(-1)).toBe('?from=2027-01-01&to=2027-01-31')

    await wrapper.get('select').setValue('last_6_months')
    await flushPromises()
    expect(replace).toHaveBeenCalledTimes(2)
    expect(replace).toHaveBeenLastCalledWith({ path: '/reports/cash-flow', query: {} })
    expect(push).not.toHaveBeenCalled()
    expect(router.currentRoute.value.fullPath).toBe('/reports/cash-flow')
    expect(asked.at(-1)).toBe('?from=2026-08-01&to=2027-01-31')
  })

  it('shows loading while the report is pending', async () => {
    reportMode = 'pending'
    const { wrapper } = await open('/reports/cash-flow')
    expect(wrapper.text()).toContain('Loading…')
    expect(wrapper.find('table').exists()).toBe(false)
    expect(wrapper.find('[data-testid="cash-flow-chart-slot"]').exists()).toBe(false)
  })

  it('replaces the old table with Loading while a new period is pending', async () => {
    const { wrapper } = await open('/reports/cash-flow')
    expect(wrapper.find('table').exists()).toBe(true)
    reportMode = 'pending'
    await wrapper.get('select').setValue('this_month')
    await flushPromises()
    expect(wrapper.text()).toContain('Loading…')
    expect(wrapper.find('table').exists()).toBe(false)
    expect(wrapper.find('[data-testid="cash-flow-chart-slot"]').exists()).toBe(false)
  })

  it('shows the report error in an alert', async () => {
    reportMode = 'fail'
    const { wrapper } = await open('/reports/cash-flow')
    expect(wrapper.get('[role="alert"]').text()).toBe('The report broke.')
    expect(wrapper.find('table').exists()).toBe(false)
  })

  it('asks for nothing while custom days are unfinished or the wrong way round', async () => {
    const backwards = await open('/reports/cash-flow?period=custom&from=2027-02-01&to=2027-01-01')
    expect(backwards.wrapper.get('[role="status"]').text()).toBe(
      'The first day has to be on or before the last.',
    )
    const missing = await open('/reports/cash-flow?period=custom')
    expect(missing.wrapper.get('[role="status"]').text()).toBe('Pick the first and the last day.')
    expect(asked).toEqual([])
  })

  it('lists months newest first, marks only the household’s current month so far, and words negatives', async () => {
    const { wrapper } = await open('/reports/cash-flow')
    expect(wrapper.get('caption').text()).toBe('Cash flow by month')
    expect(wrapper.findAll('thead th').map((th) => th.text())).toEqual([
      'Month',
      'Income',
      'Spending',
      'Saved',
      'Left over',
    ])
    expect(headings(wrapper)).toEqual([
      'Jan 2027 so far',
      'Dec 2026',
      'Nov 2026',
      'Oct 2026',
      'Sep 2026',
      'Aug 2026',
    ])
    const january = rowFor(wrapper, 'Jan 2027 so far')
    expect(amounts(january)).toEqual(['$1,000.00', '$3,000.00', '\u2212$500.00', '\u2212$1,500.00'])
    expect(labelledCells(january)).toEqual([
      ['Income', '$1,000.00'],
      ['Spending', '$3,000.00'],
      ['Saved', '\u2212$500.00'],
      ['Left over', '\u2212$1,500.00'],
    ])
    expect(january.text()).toContain('Taken out of savings')
    expect(january.text()).toContain('More out than in')
    const december = rowFor(wrapper, 'Dec 2026')
    expect(amounts(december)).toEqual(['$5,000.00', '$1,200.00', '$500.00', '$3,300.00'])
    expect(december.text()).not.toContain('Taken out of savings')
    expect(december.text()).not.toContain('More out than in')
    const zero = rowFor(wrapper, 'Aug 2026')
    expect(amounts(zero)).toEqual(['$0.00', '$0.00', '$0.00', '$0.00'])
    expect(zero.text()).not.toContain('Taken out of savings')
    expect(zero.text()).not.toContain('More out than in')
  })

  it('keeps labels and notes on one line and leaves a gap above an open panel', async () => {
    const { wrapper } = await open('/reports/cash-flow')
    expect(wrapper.findComponent(CashFlowView).classes()).toContain('lg:max-w-3xl')
    const january = rowFor(wrapper, 'Jan 2027 so far')
    const title = january.findAll('span').find((span) => span.text() === 'Jan 2027 so far')
    expect(title?.classes()).toContain('whitespace-nowrap')
    const zero = rowFor(wrapper, 'Aug 2026')
    expect(zero.get('span.whitespace-nowrap').text()).toBe('Aug 2026')
    const notes = january
      .findAll('span')
      .filter((span) => ['Taken out of savings', 'More out than in'].includes(span.text()))
    expect(notes.map((note) => note.text())).toEqual(['Taken out of savings', 'More out than in'])
    for (const note of notes) expect(note.classes()).toContain('whitespace-nowrap')
    const button = january.get('button')
    const controls = button.attributes('aria-controls')
    if (controls === undefined) throw new Error('the month button has no aria-controls')
    await button.trigger('click')
    expect(wrapper.get(`#${controls}`).get('td').classes()).toContain('pt-2')
  })

  it('opens and closes a month’s parts with aria-expanded, and several may be open together', async () => {
    const { wrapper } = await open('/reports/cash-flow')
    expect(rowFor(wrapper, 'Aug 2026').find('button').exists()).toBe(false)
    const january = rowFor(wrapper, 'Jan 2027 so far')
    const button = january.get('button')
    expect(button.attributes('aria-expanded')).toBe('false')
    expect(button.classes()).toContain('min-h-11')
    const controls = button.attributes('aria-controls')
    if (controls === undefined) throw new Error('the month button has no aria-controls')
    expect(wrapper.find(`#${controls}`).exists()).toBe(false)
    await button.trigger('click')
    expect(button.attributes('aria-expanded')).toBe('true')
    const parts = wrapper.get(`#${controls}`)
    const sections = parts.findAll('section')
    expect(sections.map((section) => section.get('h3').text())).toEqual(['Income', 'Spending'])
    const income = sections[0]
    const spending = sections[1]
    if (income === undefined || spending === undefined) throw new Error('missing a side')
    expect(rowsOf(income)).toEqual([
      ['Fake wage', '$600.00'],
      ['Fake bonus', '$400.00'],
    ])
    expect(rowsOf(spending)).toEqual([
      ['Fake group', '$2,500.00'],
      ['Fake refund', '\u2212$200.00'],
      ['Uncategorized', '$700.00'],
    ])

    const december = rowFor(wrapper, 'Dec 2026')
    const decButton = december.get('button')
    await decButton.trigger('click')
    expect(decButton.attributes('aria-expanded')).toBe('true')
    expect(button.attributes('aria-expanded')).toBe('true')
    const decControls = decButton.attributes('aria-controls')
    if (decControls === undefined) throw new Error('the month button has no aria-controls')
    const decParts = wrapper.get(`#${decControls}`)
    const decSections = decParts.findAll('section')
    expect(decSections.map((section) => section.get('h3').text())).toEqual(['Income', 'Spending'])
    expect(decParts.text()).not.toContain('Uncategorized')
    const decIncome = decSections[0]
    const decSpending = decSections[1]
    if (decIncome === undefined || decSpending === undefined) {
      throw new Error('missing a side of the breakdown')
    }
    expect(rowsOf(decIncome)).toEqual([['Fake salary', '$5,000.00']])
    expect(rowsOf(decSpending)).toEqual([['Fake home', '$1,200.00']])

    await button.trigger('click')
    expect(button.attributes('aria-expanded')).toBe('false')
    expect(wrapper.find(`#${controls}`).exists()).toBe(false)
    expect(decButton.attributes('aria-expanded')).toBe('true')
  })

  it('skips an empty side and a null Uncategorized in a month’s parts', async () => {
    answer = {
      months: [
        month('2026-12', {
          income_minor: 100,
          left_over_minor: 100,
          income_categories: [
            { category_id: 1, group_id: 1, name: 'Only income', amount_minor: 100 },
          ],
          uncategorized_minor: null,
        }),
        month('2027-01', {
          spending_minor: 100,
          left_over_minor: -100,
          uncategorized_minor: 100,
        }),
      ],
    }
    const { wrapper } = await open('/reports/cash-flow')
    const decToggle = rowFor(wrapper, 'Dec 2026').get('button')
    const decControls = decToggle.attributes('aria-controls')
    if (decControls === undefined) throw new Error('no aria-controls')
    await decToggle.trigger('click')
    const incomeOnly = wrapper.get(`#${decControls}`)
    expect(incomeOnly.findAll('section').map((section) => section.get('h3').text())).toEqual([
      'Income',
    ])
    expect(incomeOnly.text()).not.toContain('Spending')
    expect(incomeOnly.text()).not.toContain('Uncategorized')

    const janToggle = rowFor(wrapper, 'Jan 2027 so far').get('button')
    const janControls = janToggle.attributes('aria-controls')
    if (janControls === undefined) throw new Error('no aria-controls')
    await janToggle.trigger('click')
    const uncategorizedOnly = wrapper.get(`#${janControls}`)
    const spendingOnly = uncategorizedOnly.findAll('section')[0]
    if (spendingOnly === undefined) throw new Error('missing the spending side')
    expect(uncategorizedOnly.findAll('section').map((section) => section.get('h3').text())).toEqual(
      ['Spending'],
    )
    expect(rowsOf(spendingOnly)).toEqual([['Uncategorized', '$1.00']])
  })

  it('shows the empty message only when no month moved money or has parts', async () => {
    answer = { months: [month('2026-12'), month('2027-01')] }
    const empty = await open('/reports/cash-flow')
    const message = empty.wrapper
      .findAll('p')
      .find((p) => p.text() === 'No money in or out in this period.')
    expect(message).toBeDefined()
    expect(message?.classes()).toEqual(
      expect.arrayContaining(['rounded-xl', 'border', 'p-8', 'text-center']),
    )
    expect(empty.wrapper.find('table').exists()).toBe(false)
    expect(empty.wrapper.find('[data-testid="cash-flow-chart-slot"]').exists()).toBe(false)
    expect(chart(empty.wrapper).exists()).toBe(false)

    answer = {
      months: [
        month('2027-01', {
          income_categories: [{ category_id: 1, group_id: 1, name: 'Zero', amount_minor: 0 }],
        }),
      ],
    }
    const withParts = await open('/reports/cash-flow')
    expect(withParts.wrapper.text()).not.toContain('No money in or out in this period.')
    expect(withParts.wrapper.find('table').exists()).toBe(true)
    expect(withParts.wrapper.find('[data-testid="cash-flow-chart-slot"]').exists()).toBe(true)
    expect(chart(withParts.wrapper).exists()).toBe(true)
  })

  it('keeps the table when the chart chunk fails to load', async () => {
    vi.resetModules()
    vi.doMock('@/components/CashFlowChart.vue', () => {
      throw new Error('The chart chunk failed to load.')
    })
    try {
      const { default: BrokenView } = await import('./CashFlowView.vue')
      const { wrapper } = await open('/reports/cash-flow', BrokenView)
      expect(headings(wrapper)).toHaveLength(6)
      expect(wrapper.find('table').exists()).toBe(true)
      expect(wrapper.find('[data-testid="cash-flow-chart-slot"]').exists()).toBe(false)
      expect(chart(wrapper).exists()).toBe(false)
    } finally {
      vi.doUnmock('@/components/CashFlowChart.vue')
      vi.resetModules()
    }
  })
})
