import { afterEach, describe, expect, it, vi } from 'vitest'
import { cssColor, resolveColor } from './echarts'

afterEach(() => {
  vi.unstubAllGlobals()
})

describe('ECharts colors', () => {
  it('turns a computed color(srgb ...) into rgb()', () => {
    expect(cssColor('color(srgb 0.18 0.35 0.65)')).toBe('rgb(46, 89, 166)')
  })

  it('reads exponents, clamps channels and treats none as zero', () => {
    expect(cssColor('color(srgb 1e-05 0.5 0.999)')).toBe('rgb(0, 128, 255)')
    expect(cssColor('color(srgb -0.2 2 none)')).toBe('rgb(0, 255, 0)')
    expect(cssColor('color(srgb none 0.25 0)')).toBe('rgb(0, 64, 0)')
  })

  it('emits rgba() for an alpha channel', () => {
    expect(cssColor('color(srgb 0.18 0.35 0.65 / 0.5)')).toBe('rgba(46, 89, 166, 0.5)')
    expect(cssColor('color(srgb 0 0 0 / none)')).toBe('rgba(0, 0, 0, 0)')
  })

  it('leaves rgb(), rgba() and hex colors as they are', () => {
    expect(cssColor('rgb(46, 89, 166)')).toBe('rgb(46, 89, 166)')
    expect(cssColor('rgba(46, 89, 166, 0.5)')).toBe('rgba(46, 89, 166, 0.5)')
    expect(cssColor('#2e59a6')).toBe('#2e59a6')
  })

  it('resolves a token through a fresh color-mix probe and removes it', () => {
    const seen: string[] = []
    vi.stubGlobal('getComputedStyle', (element: Element) => {
      seen.push((element as HTMLElement).style.color)
      return { color: 'color(srgb 0.18 0.35 0.65)' } as CSSStyleDeclaration
    })
    expect(resolveColor('var(--cat-3)')).toBe('rgb(46, 89, 166)')
    expect(seen).toEqual(['color-mix(in srgb, var(--cat-3) 100%, transparent)'])
    expect(document.body.children).toHaveLength(0)
  })
})
