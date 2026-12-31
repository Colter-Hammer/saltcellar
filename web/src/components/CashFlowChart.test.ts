import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { nextTick } from 'vue'
import type { CashFlowMonth } from '@/api/reports'
import CashFlowChart from './CashFlowChart.vue'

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

interface MarkLine {
  silent: boolean
  animation: boolean
  symbol: string[]
  label: { show: boolean }
  lineStyle: { color: string; width: number; type: string }
  data: { yAxis: number }[]
}

interface ChartSeries {
  name: string
  type: string
  silent?: boolean
  data: number[]
  itemStyle?: { color: string }
  lineStyle?: { color: string }
  showSymbol?: boolean
  symbol?: string
  markLine?: MarkLine
}

interface ChartOption {
  animation: boolean
  grid: Record<string, unknown>
  xAxis: {
    type: string
    data: string[]
    axisLine?: { onZero?: boolean }
    axisLabel?: {
      interval?: number | string
      showMaxLabel?: boolean
      hideOverlap?: boolean
    }
  }
  yAxis: {
    show?: boolean
    axisLabel?: { show?: boolean; formatter?: (value: number) => string }
  }
  series: ChartSeries[]
}

interface ChartTheme {
  textStyle: { color: string }
}

const PALETTE_SHIFT: Record<string, number> = {
  'deep-blue': 0,
  sage: 0.03,
  plum: 0.06,
  'slate-teal': 0.09,
}

function tokenValue(token: string, dark: boolean, palette: string): string {
  const shift = PALETTE_SHIFT[palette] ?? 0
  if (token === '--chart-in') {
    return dark ? `${(0.3 + shift).toFixed(2)} 0.80 0.40` : `${(0.1 + shift).toFixed(2)} 0.50 0.20`
  }
  if (token === '--chart-out') return dark ? '0.90 0.40 0.30' : '0.70 0.20 0.10'
  if (token === '--foreground') return dark ? '0.90 0.92 0.95' : '0.06 0.09 0.13'
  if (token === '--muted-foreground') {
    return dark
      ? `${(0.62 + shift).toFixed(2)} 0.65 0.70`
      : `${(0.33 + shift).toFixed(2)} 0.37 0.43`
  }
  if (token === '--border') return dark ? '0.20 0.22 0.25' : '0.85 0.87 0.91'
  return '0 0 0'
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

const months: CashFlowMonth[] = [
  month('2026-11', {
    income_minor: 300000,
    spending_minor: 120000,
    saved_minor: 50000,
    left_over_minor: 130000,
  }),
  month('2026-12', {
    income_minor: 0,
    spending_minor: 1200,
    saved_minor: -3500,
    left_over_minor: 2300,
  }),
  month('2027-01', {
    income_minor: 100,
    spending_minor: 300,
    saved_minor: 0,
    left_over_minor: -200,
  }),
]

let cleanups: (() => void)[]
let computedCalls: number
let listeners: Set<(event: MediaQueryListEvent) => void>
let reduced: boolean

beforeEach(() => {
  cleanups = []
  computedCalls = 0
  listeners = new Set()
  reduced = false
  document.documentElement.removeAttribute('data-palette')
  document.documentElement.classList.remove('dark')
  vi.stubGlobal('getComputedStyle', (element: Element) => {
    computedCalls += 1
    if (element === document.body) {
      return { color: '', fontFamily: 'Inter Variable, sans-serif' } as CSSStyleDeclaration
    }
    const css = (element as HTMLElement).style.color
    const token = /var\((--[^)]+)\)/.exec(css)?.[1] ?? ''
    const dark = document.documentElement.classList.contains('dark')
    const palette = document.documentElement.dataset.palette ?? 'deep-blue'
    const channels = tokenValue(token, dark, palette).split(' ').map(Number)
    return {
      color: `color(srgb ${channels.map((channel) => channel.toFixed(2)).join(' ')})`,
      fontFamily: '',
    } as CSSStyleDeclaration
  })
  vi.stubGlobal(
    'matchMedia',
    (query: string) =>
      ({
        matches: query === '(prefers-reduced-motion: reduce)' && reduced,
        addEventListener: (_type: string, listener: (event: MediaQueryListEvent) => void) => {
          listeners.add(listener)
        },
        removeEventListener: (_type: string, listener: (event: MediaQueryListEvent) => void) => {
          listeners.delete(listener)
        },
      }) as unknown as MediaQueryList,
  )
  vi.stubGlobal(
    'fetch',
    vi.fn((request: Request) => {
      const { pathname } = new URL(request.url)
      if (pathname === '/api/v1/household') {
        return Promise.resolve(Response.json({ currency: 'USD', timezone: 'UTC' }))
      }
      if (pathname === '/api/v1/profile') {
        return Promise.resolve(
          Response.json({
            username: 'sam',
            display_name: 'Sam',
            display_locale: 'en-US',
            week_start: null,
            palette: null,
          }),
        )
      }
      return Promise.resolve(Response.json({}))
    }),
  )
})

afterEach(() => {
  for (const cleanup of cleanups.splice(0)) cleanup()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
  document.documentElement.removeAttribute('data-palette')
  document.documentElement.classList.remove('dark')
})

async function mountChart(options: { months?: readonly CashFlowMonth[]; compact?: boolean } = {}) {
  const props: { months: readonly CashFlowMonth[]; compact?: boolean } = {
    months: options.months ?? months,
  }
  if (options.compact !== undefined) props.compact = options.compact
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const wrapper = mount(CashFlowChart, {
    props,
    global: { plugins: [[VueQueryPlugin, { queryClient }]] },
  })
  let unmounted = false
  const unmount = () => {
    if (unmounted) return
    unmounted = true
    wrapper.unmount()
  }
  cleanups.push(unmount)
  await flushPromises()
  return { wrapper, unmount }
}

function chart(wrapper: VueWrapper) {
  return wrapper.findComponent({ name: 'VChartStub' })
}

function option(wrapper: VueWrapper): ChartOption {
  return chart(wrapper).props('option') as ChartOption
}

function theme(wrapper: VueWrapper): ChartTheme {
  return chart(wrapper).props('theme') as ChartTheme
}

function seriesColors(wrapper: VueWrapper): string[] {
  return option(wrapper).series.map((series) => series.itemStyle?.color ?? '')
}

function setReduced(value: boolean) {
  reduced = value
  for (const listener of listeners) listener({ matches: value } as MediaQueryListEvent)
}

describe('CashFlowChart', () => {
  it('draws Income, Spending and Saved bars and a Left over line, oldest first', async () => {
    const { wrapper } = await mountChart()
    const drawn = option(wrapper)
    expect(drawn.animation).toBe(true)
    expect(drawn.series.map((series) => [series.name, series.type])).toEqual([
      ['Income', 'bar'],
      ['Spending', 'bar'],
      ['Saved', 'bar'],
      ['Left over', 'line'],
    ])
    expect(drawn.series.map((series) => series.silent)).toEqual([true, true, true, true])
    expect(drawn.series.map((series) => series.data)).toEqual([
      [300000, 0, 100],
      [120000, 1200, 300],
      [50000, -3500, 0],
      [130000, 2300, -200],
    ])
    expect(drawn.series.map((series) => series.itemStyle?.color)).toEqual([
      'rgb(26, 128, 51)',
      'rgb(179, 51, 26)',
      'rgb(84, 94, 110)',
      'rgb(15, 23, 33)',
    ])
    expect(drawn.series[3]?.lineStyle?.color).toBe('rgb(15, 23, 33)')
    expect(drawn.series[3]).toMatchObject({ showSymbol: true, symbol: 'circle' })
    expect(drawn.xAxis).toMatchObject({
      type: 'category',
      data: ['Nov\n2026', 'Dec', 'Jan\n2027'],
      axisLine: { onZero: false },
    })
    expect(drawn).not.toHaveProperty('tooltip')
    expect(drawn).not.toHaveProperty('legend')
    expect(drawn.yAxis.axisLabel?.formatter?.(1234567)).toBe('$12K')
    expect(drawn.yAxis.axisLabel?.formatter?.(-1234567)).toBe('\u2212$12K')
  })

  it('keeps a single month’s Left over point visible', async () => {
    const { wrapper } = await mountChart({
      months: [month('2026-12', { left_over_minor: -200 })],
    })
    const drawn = option(wrapper)
    expect(drawn.xAxis.data).toEqual(['Dec\n2026'])
    expect(drawn.series[3]?.data).toEqual([-200])
    expect(drawn.series[3]).toMatchObject({ type: 'line', showSymbol: true })
  })

  it('shows every month label for up to 6 months and leaves longer ranges to ECharts', async () => {
    const sixMonths = Array.from({ length: 6 }, (_, index) =>
      month(`2026-${String(index + 7).padStart(2, '0')}`),
    )
    const six = await mountChart({ months: sixMonths })
    expect(option(six.wrapper).xAxis.data[0]).toBe('Jul\n2026')
    expect(option(six.wrapper).xAxis.axisLabel).toMatchObject({
      interval: 0,
      showMaxLabel: true,
      hideOverlap: true,
    })
    const seven = await mountChart({ months: [...sixMonths, month('2027-01')] })
    const longer = option(seven.wrapper).xAxis.axisLabel
    expect(longer?.showMaxLabel).toBe(true)
    expect(longer?.hideOverlap).toBe(true)
    expect(longer).not.toHaveProperty('interval')
  })

  it('marks zero with a thin muted solid line on the first series in both modes', async () => {
    const full = await mountChart()
    const compact = await mountChart({ compact: true })
    const expected = {
      silent: true,
      animation: false,
      symbol: ['none', 'none'],
      label: { show: false },
      lineStyle: { color: 'rgb(84, 94, 110)', width: 1, type: 'solid' },
      data: [{ yAxis: 0 }],
    }
    for (const mounted of [full, compact]) {
      const drawn = option(mounted.wrapper)
      expect(drawn.series[0]?.markLine).toEqual(expected)
      expect(drawn.series.slice(1).every((series) => series.markLine === undefined)).toBe(true)
    }
  })

  it('drops the value labels, split lines and legend when compact', async () => {
    const full = await mountChart()
    const compact = await mountChart({ compact: true })
    expect(full.wrapper.findAll('ul')).toHaveLength(1)
    expect(compact.wrapper.findAll('ul')).toHaveLength(0)
    const fullOption = option(full.wrapper)
    const compactOption = option(compact.wrapper)
    expect(fullOption.yAxis.show).not.toBe(false)
    expect(fullOption.yAxis.axisLabel?.show).not.toBe(false)
    expect(compactOption.yAxis).toEqual({ type: 'value', show: false })
    expect(compactOption.grid).toEqual({
      left: 0,
      right: 0,
      top: 2,
      bottom: 0,
    })
    expect(fullOption.grid).toEqual({ left: 0, right: 8, top: 8, bottom: 0 })
    expect(compactOption.series.map((series) => series.name)).toEqual(
      fullOption.series.map((series) => series.name),
    )
    expect(compactOption.series.map((series) => series.itemStyle?.color)).toEqual(
      fullOption.series.map((series) => series.itemStyle?.color),
    )
  })

  it('shows the HTML legend in order, outside the hidden canvas wrapper', async () => {
    const { wrapper } = await mountChart()
    const hidden = wrapper.get('[data-testid="cash-flow-chart"]')
    expect(hidden.attributes('aria-hidden')).toBe('true')
    expect(hidden.find('a, button, input, select, textarea, [tabindex]').exists()).toBe(false)
    expect(hidden.find('ul').exists()).toBe(false)
    const legend = wrapper.get('ul')
    expect(legend.attributes('aria-label')).toBe('Chart legend')
    expect(legend.findAll('li').map((item) => item.text())).toEqual([
      'Income',
      'Spending',
      'Saved',
      'Left over',
    ])
    const swatches = legend.findAll('li span')
    expect(swatches.map((swatch) => swatch.classes())).toEqual([
      expect.arrayContaining(['size-2.5', 'rounded-[2px]', 'bg-chart-in']),
      expect.arrayContaining(['size-2.5', 'rounded-[2px]', 'bg-chart-out']),
      expect.arrayContaining(['size-2.5', 'rounded-[2px]', 'bg-muted-foreground']),
      expect.arrayContaining(['h-0.5', 'w-3', 'rounded-full', 'bg-foreground']),
    ])
    for (const swatch of swatches.slice(0, 3)) {
      expect(swatch.classes()).not.toContain('rounded-sm')
      expect(swatch.classes()).not.toContain('rounded-full')
    }
  })

  it('recomputes the theme and colors on a palette or dark change, and stops after unmount', async () => {
    const disconnect = vi.spyOn(MutationObserver.prototype, 'disconnect')
    const { wrapper, unmount } = await mountChart()
    expect(seriesColors(wrapper)).toEqual([
      'rgb(26, 128, 51)',
      'rgb(179, 51, 26)',
      'rgb(84, 94, 110)',
      'rgb(15, 23, 33)',
    ])
    expect(option(wrapper).series[0]?.markLine?.lineStyle.color).toBe('rgb(84, 94, 110)')
    document.documentElement.dataset.palette = 'plum'
    await flushPromises()
    expect(seriesColors(wrapper)[0]).toBe('rgb(41, 128, 51)')
    expect(option(wrapper).series[0]?.markLine?.lineStyle.color).toBe('rgb(99, 94, 110)')
    document.documentElement.classList.add('dark')
    await flushPromises()
    expect(seriesColors(wrapper)).toEqual([
      'rgb(92, 204, 102)',
      'rgb(230, 102, 77)',
      'rgb(173, 166, 179)',
      'rgb(230, 235, 242)',
    ])
    expect(option(wrapper).series[0]?.markLine?.lineStyle.color).toBe('rgb(173, 166, 179)')
    expect(theme(wrapper).textStyle.color).toBe('rgb(230, 235, 242)')
    const calls = computedCalls
    unmount()
    expect(disconnect).toHaveBeenCalledTimes(1)
    document.documentElement.classList.remove('dark')
    document.documentElement.dataset.palette = 'sage'
    await flushPromises()
    expect(computedCalls).toBe(calls)
  })

  it('turns animation off under reduced motion and follows a change while mounted', async () => {
    const off = await mountChart()
    expect(option(off.wrapper).animation).toBe(true)
    off.unmount()

    reduced = true
    const on = await mountChart()
    expect(option(on.wrapper).animation).toBe(false)
    setReduced(false)
    await nextTick()
    expect(option(on.wrapper).animation).toBe(true)
    setReduced(true)
    await nextTick()
    expect(option(on.wrapper).animation).toBe(false)
    expect(listeners.size).toBe(1)
    on.unmount()
    expect(listeners.size).toBe(0)
  })
})
