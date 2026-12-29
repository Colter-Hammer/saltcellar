// Charts' one theme (docs/styling.md#charts). ECharts can't read CSS custom properties or oklch(),
// so the theme resolves the design tokens through the browser and rebuilds when the palette or
// mode changes on <html>. Every chart reads its colors from here.
import { computed, onBeforeUnmount, onMounted, shallowRef } from 'vue'

const CAT_COLORS = Array.from({ length: 12 }, (_, index) => `--cat-${String(index + 1)}`)

/**
 * A computed CSS color as ECharts can draw it: `color(srgb ...)` becomes rgb()/rgba(); other
 * forms pass through unchanged.
 */
export function cssColor(value: string): string {
  const match = /^color\(\s*srgb\s+([^/)]+?)\s*(?:\/\s*([^)]+?)\s*)?\)$/.exec(value.trim())
  if (match === null) return value
  const channels = (match[1] ?? '').trim().split(/\s+/)
  const numbers = channels.map((token) => {
    const channel = token === 'none' ? 0 : Number(token)
    return Math.min(255, Math.max(0, Math.round(channel * 255)))
  })
  const [red = 0, green = 0, blue = 0] = numbers
  const alpha = match[2]?.trim()
  if (alpha === undefined) return `rgb(${String(red)}, ${String(green)}, ${String(blue)})`
  const opacity = alpha === 'none' ? 0 : Number(alpha)
  return `rgba(${String(red)}, ${String(green)}, ${String(blue)}, ${String(opacity)})`
}

/** Resolves a CSS color through a fresh probe in the document, so ECharts gets a plain color. */
export function resolveColor(css: string): string {
  const probe = document.createElement('span')
  probe.style.color = `color-mix(in srgb, ${css} 100%, transparent)`
  document.body.append(probe)
  const computed = getComputedStyle(probe).color
  probe.remove()
  return cssColor(computed)
}

/** The ECharts theme for every chart, read from the design tokens on screen now. */
function chartTheme(resolve: (css: string) => string): Record<string, unknown> {
  const border = resolve('var(--border)')
  const axis = () => ({
    axisLine: { lineStyle: { color: border } },
    axisTick: { lineStyle: { color: border } },
    splitLine: { lineStyle: { color: border } },
    axisLabel: { color: resolve('var(--muted-foreground)') },
  })
  return {
    color: CAT_COLORS.map((token) => resolve(`var(${token})`)),
    backgroundColor: 'transparent',
    textStyle: {
      color: resolve('var(--foreground)'),
      fontFamily: getComputedStyle(document.body).fontFamily,
    },
    categoryAxis: axis(),
    valueAxis: axis(),
    legend: { textStyle: { color: resolve('var(--foreground)') } },
  }
}

/**
 * The reactive chart theme and color resolution. One observer on <html> watches the palette and
 * dark class, replacing the resolved-color cache so both the theme and the option recompute;
 * vue-echarts 8 applies a changed theme with setTheme and re-applies the option.
 */
export function useEchartsTheme() {
  const resolved = shallowRef(new Map<string, string>())
  let observer: MutationObserver | undefined
  onMounted(() => {
    observer = new MutationObserver(() => {
      resolved.value = new Map()
    })
    observer.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ['data-palette', 'class'],
    })
  })
  onBeforeUnmount(() => {
    observer?.disconnect()
    observer = undefined
  })
  function color(css: string): string {
    const cache = resolved.value
    const known = cache.get(css)
    if (known !== undefined) return known
    const value = resolveColor(css)
    cache.set(css, value)
    return value
  }
  const theme = computed(() => chartTheme(color))
  return { theme, color }
}
