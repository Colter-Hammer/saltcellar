import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { nextTick } from 'vue'
import type { CategoryGroup } from '@/api/categories'
import type { SpendingRow } from '@/lib/spending'
import SpendingDonut from './SpendingDonut.vue'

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

interface Slice {
  name: string
  value: number
  itemStyle: { color: string }
}

interface Axis {
  axisLine: { lineStyle: { color: string } }
  axisTick: { lineStyle: { color: string } }
  splitLine: { lineStyle: { color: string } }
  axisLabel: { color: string }
}

interface Option {
  animation: boolean
  series: {
    type: string
    radius: string[]
    startAngle: number
    clockwise: boolean
    minAngle: number
    cursor: string
    label: { show: boolean }
    labelLine: { show: boolean }
    itemStyle: { borderColor: string; borderWidth: number }
    data: Slice[]
  }[]
}

interface Theme {
  color: string[]
  backgroundColor: string
  textStyle: { color: string; fontFamily: string }
  categoryAxis: Axis
  valueAxis: Axis
  legend: { textStyle: { color: string } }
}

const groups: CategoryGroup[] = [
  { id: 1, name: 'Food', kind: 'expense', hidden: false, icon: null, categories: [] },
  { id: 2, name: 'Pets', kind: 'expense', hidden: false, icon: null, categories: [] },
]

const rows: SpendingRow[] = [
  { id: 1, name: 'Food', minor: 30000, share: 0.75 },
  { id: null, name: 'Uncategorized', minor: 10000, share: 0.25 },
  { id: 2, name: 'Fun', minor: -2000, share: null },
]

const PALETTE_SHIFT: Record<string, number> = {
  'deep-blue': 0,
  sage: 0.03,
  plum: 0.06,
  'slate-teal': 0.09,
}

function tokenValue(token: string, dark: boolean, palette: string): string {
  if (token === '--background') return dark ? '0.05 0.06 0.09' : '0.98 0.99 1'
  if (token === '--foreground') return dark ? '0.9 0.92 0.95' : '0.06 0.09 0.13'
  if (token === '--border') return dark ? '0.2 0.22 0.25' : '0.85 0.87 0.91'
  if (token === '--muted-foreground') return dark ? '0.62 0.65 0.7' : '0.33 0.37 0.43'
  const match = /^--cat-(\d+)$/.exec(token)
  if (match !== null) {
    const n = Number(match[1] ?? '0')
    const red = (dark ? 0.5 : 0.2) + n * 0.01 + (PALETTE_SHIFT[palette] ?? 0)
    const green = 0.04 * n
    const blue = 0.3 + (n % 3) * 0.1
    return `${red.toFixed(2)} ${green.toFixed(2)} ${blue.toFixed(2)}`
  }
  return '0 0 0'
}

let computedCalls: number
let probeStyles: string[]
let cleanups: (() => void)[]
let listeners: Set<(event: MediaQueryListEvent) => void>
let reduced: boolean

beforeEach(() => {
  computedCalls = 0
  probeStyles = []
  cleanups = []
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
    probeStyles.push(css)
    const shifted =
      /oklch\(from var\((--cat-\d+)\) calc\(l \+ (\d+) \* var\(--cat-cycle-shift\)\) c h\)/.exec(
        css,
      )
    const token = shifted?.[1] ?? /var\((--[^)]+)\)/.exec(css)?.[1] ?? ''
    const dark = document.documentElement.classList.contains('dark')
    const palette = document.documentElement.dataset.palette ?? 'deep-blue'
    const channels = tokenValue(token, dark, palette).split(' ').map(Number)
    if (shifted !== null) {
      const round = Number(shifted[2] ?? '0')
      channels[0] = (channels[0] ?? 0) + round * (dark ? 0.08 : -0.08)
    }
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
})

afterEach(() => {
  for (const cleanup of cleanups.splice(0)) cleanup()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
  document.documentElement.removeAttribute('data-palette')
  document.documentElement.classList.remove('dark')
})

function mountDonut(
  overrides: { rows?: readonly SpendingRow[]; groups?: readonly CategoryGroup[] } = {},
) {
  const wrapper = mount(SpendingDonut, {
    props: {
      rows: overrides.rows ?? rows,
      groups: overrides.groups ?? groups,
    },
  })
  let unmounted = false
  const unmount = () => {
    if (unmounted) return
    unmounted = true
    wrapper.unmount()
  }
  cleanups.push(unmount)
  return { wrapper, unmount }
}

function chart(wrapper: VueWrapper) {
  return wrapper.findComponent({ name: 'VChartStub' })
}

function option(wrapper: VueWrapper): Option {
  return chart(wrapper).props('option') as Option
}

function theme(wrapper: VueWrapper): Theme {
  return chart(wrapper).props('theme') as Theme
}

function sliceColors(wrapper: VueWrapper): string[] {
  return (option(wrapper).series[0]?.data ?? []).map((slice) => slice.itemStyle.color)
}

interface NativeLike {
  cancelable: boolean
  preventDefault: () => void
}

interface StubClick {
  dataIndex?: number
  event?: { event: NativeLike }
}

interface StubVm {
  $emit: (event: 'click', payload: StubClick) => void
}

function clickSlice(wrapper: VueWrapper, dataIndex?: number, native?: NativeLike) {
  const payload: StubClick = {}
  if (dataIndex !== undefined) payload.dataIndex = dataIndex
  if (native !== undefined) payload.event = { event: native }
  const vm = chart(wrapper).vm as unknown as StubVm
  vm.$emit('click', payload)
}

function setReduced(value: boolean) {
  reduced = value
  for (const listener of listeners) listener({ matches: value } as MediaQueryListEvent)
}

describe('SpendingDonut', () => {
  it('draws a slice per row that spent something, in its group color or the muted color', () => {
    const { wrapper } = mountDonut({
      rows: [
        { id: 1, name: 'Food', minor: 30000, share: 0.6 },
        { id: null, name: 'Uncategorized', minor: 10000, share: 0.2 },
        { id: 99, name: 'Missing group', minor: 5000, share: 0.1 },
        { id: 2, name: 'Pets', minor: 5000, share: 0.1 },
        { id: 3, name: 'Refund', minor: -2000, share: null },
        { id: 4, name: 'Zero', minor: 0, share: null },
      ],
    })
    const data = option(wrapper).series[0]?.data ?? []
    expect(data.map((slice) => [slice.name, slice.value, slice.itemStyle.color])).toEqual([
      ['Food', 30000, 'rgb(54, 10, 102)'],
      ['Uncategorized', 10000, 'rgb(84, 94, 110)'],
      ['Missing group', 5000, 'rgb(84, 94, 110)'],
      ['Pets', 5000, 'rgb(56, 20, 128)'],
    ])
  })

  it('draws the donut with the theme and no labels, legend or tooltip', () => {
    const { wrapper } = mountDonut()
    const drawn = option(wrapper)
    expect(drawn.animation).toBe(true)
    expect(drawn).not.toHaveProperty('tooltip')
    expect(drawn).not.toHaveProperty('legend')
    expect(drawn.series[0]).toMatchObject({
      type: 'pie',
      radius: ['60%', '90%'],
      startAngle: 90,
      clockwise: true,
      minAngle: 3,
      cursor: 'pointer',
      label: { show: false },
      labelLine: { show: false },
      emphasis: { disabled: true },
      itemStyle: { borderColor: 'rgb(250, 252, 255)', borderWidth: 2 },
    })
    const applied = theme(wrapper)
    expect(applied.color).toHaveLength(12)
    expect(applied.color[0]).toBe('rgb(54, 10, 102)')
    expect(applied.backgroundColor).toBe('transparent')
    expect(applied.textStyle).toEqual({
      color: 'rgb(15, 23, 33)',
      fontFamily: 'Inter Variable, sans-serif',
    })
    for (const axis of [applied.categoryAxis, applied.valueAxis]) {
      expect(axis).toEqual({
        axisLine: { lineStyle: { color: 'rgb(217, 222, 232)' } },
        axisTick: { lineStyle: { color: 'rgb(217, 222, 232)' } },
        splitLine: { lineStyle: { color: 'rgb(217, 222, 232)' } },
        axisLabel: { color: 'rgb(84, 94, 110)' },
      })
    }
    expect(applied.legend).toEqual({ textStyle: { color: 'rgb(15, 23, 33)' } })
    expect(chart(wrapper).props('autoresize')).toBe(true)
    const hidden = wrapper.get('[aria-hidden="true"]')
    expect(hidden.classes()).not.toContain('cursor-pointer')
    expect(hidden.find('div').exists()).toBe(true)
    expect(hidden.find('a, button, input, select, textarea, [tabindex]').exists()).toBe(false)
  })

  it('says under the donut when a row has net money in, outside the hidden wrapper', () => {
    const refund = mountDonut()
    const line = refund.wrapper.get('p')
    expect(line.text()).toBe('Anything with net money in has no slice.')
    expect(line.classes()).toEqual(expect.arrayContaining(['text-sm', 'text-muted-foreground']))
    expect(refund.wrapper.get('[aria-hidden="true"]').text()).not.toContain(
      'Anything with net money in has no slice.',
    )
    const spent = mountDonut({
      rows: [
        { id: 1, name: 'Food', minor: 30000, share: 1 },
        { id: 2, name: 'Pets', minor: 5000, share: 0 },
      ],
    })
    expect(spent.wrapper.find('p').exists()).toBe(false)
  })

  it('emits the picked row by its index, even when names repeat', () => {
    const first: SpendingRow = { id: 1, name: 'Same', minor: 100, share: 0.5 }
    const second: SpendingRow = { id: 2, name: 'Same', minor: 200, share: 0.5 }
    const { wrapper } = mountDonut({ rows: [first, second] })
    clickSlice(wrapper, 1)
    expect(wrapper.emitted('pick')).toEqual([[second]])
  })

  it('prevents the native event’s compatibility click on a slice hit', () => {
    const preventDefault = vi.fn()
    const hit = mountDonut()
    clickSlice(hit.wrapper, 0, { cancelable: true, preventDefault })
    expect(preventDefault).toHaveBeenCalledTimes(1)
    expect(hit.wrapper.emitted('pick')).toHaveLength(1)

    const uncancelable = vi.fn()
    clickSlice(hit.wrapper, 0, { cancelable: false, preventDefault: uncancelable })
    expect(uncancelable).not.toHaveBeenCalled()

    const missing = mountDonut()
    expect(() => {
      clickSlice(missing.wrapper, 0)
    }).not.toThrow()
    expect(missing.wrapper.emitted('pick')).toHaveLength(1)
  })

  it('ignores a click without a data index or with one out of range', () => {
    const { wrapper } = mountDonut()
    clickSlice(wrapper)
    clickSlice(wrapper, 99)
    expect(wrapper.emitted('pick')).toBeUndefined()
  })

  it('resolves a shifted group color through the resolver as its full string', () => {
    const manyGroups: CategoryGroup[] = Array.from({ length: 13 }, (_, index) => ({
      id: index + 1,
      name: `Group ${String(index + 1)}`,
      kind: 'expense',
      hidden: false,
      icon: null,
      categories: [],
    }))
    const { wrapper } = mountDonut({
      groups: manyGroups,
      rows: [{ id: 13, name: 'Thirteenth', minor: 5000, share: 1 }],
    })
    expect(probeStyles).toContain(
      'color-mix(in srgb, oklch(from var(--cat-1) calc(l + 1 * var(--cat-cycle-shift)) c h) 100%, transparent)',
    )
    expect(option(wrapper).series[0]?.data[0]?.itemStyle.color).toBe('rgb(33, 10, 102)')
  })

  it('recomputes the theme and slice colors on a palette or dark change, and stops after unmount', async () => {
    const disconnect = vi.spyOn(MutationObserver.prototype, 'disconnect')
    const { wrapper, unmount } = mountDonut()
    expect(theme(wrapper).color[0]).toBe('rgb(54, 10, 102)')
    expect(sliceColors(wrapper)).toEqual(['rgb(54, 10, 102)', 'rgb(84, 94, 110)'])

    document.documentElement.dataset.palette = 'plum'
    await flushPromises()
    expect(theme(wrapper).color[0]).toBe('rgb(69, 10, 102)')
    expect(sliceColors(wrapper)[0]).toBe('rgb(69, 10, 102)')

    document.documentElement.classList.add('dark')
    await flushPromises()
    expect(theme(wrapper).textStyle.color).toBe('rgb(230, 235, 242)')
    expect(theme(wrapper).color[0]).toBe('rgb(145, 10, 102)')
    expect(sliceColors(wrapper)).toEqual(['rgb(145, 10, 102)', 'rgb(158, 166, 179)'])

    const calls = computedCalls
    unmount()
    expect(disconnect).toHaveBeenCalledTimes(1)
    document.documentElement.classList.remove('dark')
    document.documentElement.dataset.palette = 'sage'
    await flushPromises()
    expect(computedCalls).toBe(calls)
  })

  it('turns animation off under reduced motion and follows a change while mounted', async () => {
    const off = mountDonut()
    expect(option(off.wrapper).animation).toBe(true)
    off.unmount()

    reduced = true
    const on = mountDonut()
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
