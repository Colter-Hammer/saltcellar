<script setup lang="ts">
// The Cash flow report's chart (docs/spec/m4-budgets-reports.md#reports): monthly Income, Spending
// and Saved bars with a Left over line. Decorative; the breakdown table beside it is the
// accessible version.
import { BarChart, LineChart } from 'echarts/charts'
import { GridComponent, MarkLineComponent } from 'echarts/components'
import { use } from 'echarts/core'
import { CanvasRenderer } from 'echarts/renderers'
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import VChart from 'vue-echarts'
import type { CashFlowMonth } from '@/api/reports'
import { axisMonthLabels, formatCompactMoney, MONTH_LABEL_LIMIT } from '@/lib/cashFlow'
import { useFormatting } from '@/lib/format'
import { useEchartsTheme } from '@/theme/echarts'

use([BarChart, LineChart, GridComponent, MarkLineComponent, CanvasRenderer])

const props = withDefaults(
  defineProps<{
    /** The report's months, oldest first. */
    months: readonly CashFlowMonth[]
    /** Small enough for Overview: no value labels, split lines or legend. */
    compact?: boolean
  }>(),
  { compact: false },
)

const formatting = useFormatting()
const { theme, color } = useEchartsTheme()

const motion = globalThis.matchMedia('(prefers-reduced-motion: reduce)')
const reducedMotion = ref(motion.matches)
function followMotion(event: MediaQueryListEvent) {
  reducedMotion.value = event.matches
}
onMounted(() => {
  motion.addEventListener('change', followMotion)
})
onBeforeUnmount(() => {
  motion.removeEventListener('change', followMotion)
})

const labels = computed(() =>
  axisMonthLabels(
    props.months.map((month) => month.month),
    formatting.value.locale,
  ),
)

const legend = [
  { name: 'Income', swatch: 'size-2.5 rounded-[2px] bg-chart-in' },
  { name: 'Spending', swatch: 'size-2.5 rounded-[2px] bg-chart-out' },
  { name: 'Saved', swatch: 'size-2.5 rounded-[2px] bg-muted-foreground' },
  { name: 'Left over', swatch: 'h-0.5 w-3 rounded-full bg-foreground' },
]

const option = computed(() => {
  const income = color('var(--chart-in)')
  const spending = color('var(--chart-out)')
  const muted = color('var(--muted-foreground)')
  const leftOver = color('var(--foreground)')
  const values = (pick: (month: CashFlowMonth) => number) =>
    props.months.map((month) => pick(month))
  return {
    animation: !reducedMotion.value,
    grid: props.compact
      ? { left: 0, right: 0, top: 2, bottom: 0 }
      : { left: 0, right: 8, top: 8, bottom: 0 },
    xAxis: {
      type: 'category' as const,
      data: labels.value,
      axisLine: { onZero: false },
      axisLabel: {
        ...(props.months.length <= MONTH_LABEL_LIMIT ? { interval: 0 } : {}),
        showMaxLabel: true,
        hideOverlap: true,
      },
    },
    yAxis: props.compact
      ? { type: 'value' as const, show: false }
      : {
          type: 'value' as const,
          axisLabel: {
            formatter: (value: number) => formatCompactMoney(value, formatting.value),
          },
        },
    series: [
      {
        name: 'Income',
        type: 'bar' as const,
        silent: true,
        data: values((month) => month.income_minor),
        itemStyle: { color: income },
        markLine: {
          silent: true,
          animation: false,
          symbol: ['none', 'none'],
          label: { show: false },
          lineStyle: { color: muted, width: 1, type: 'solid' as const },
          data: [{ yAxis: 0 }],
        },
      },
      {
        name: 'Spending',
        type: 'bar' as const,
        silent: true,
        data: values((month) => month.spending_minor),
        itemStyle: { color: spending },
      },
      {
        name: 'Saved',
        type: 'bar' as const,
        silent: true,
        data: values((month) => month.saved_minor),
        itemStyle: { color: muted },
      },
      {
        name: 'Left over',
        type: 'line' as const,
        silent: true,
        data: values((month) => month.left_over_minor),
        showSymbol: true,
        symbol: 'circle',
        symbolSize: 6,
        itemStyle: { color: leftOver },
        lineStyle: { color: leftOver },
      },
    ],
  }
})
</script>

<template>
  <div class="flex h-full flex-col">
    <div aria-hidden="true" data-testid="cash-flow-chart" class="min-h-0 flex-1">
      <VChart class="size-full" :option="option" :theme="theme" autoresize />
    </div>
    <ul
      v-if="!compact"
      aria-label="Chart legend"
      class="flex flex-wrap gap-x-4 gap-y-1 pt-1 text-xs text-muted-foreground"
    >
      <li v-for="item in legend" :key="item.name" class="flex items-center gap-1.5">
        <span :class="item.swatch" aria-hidden="true"></span>
        {{ item.name }}
      </li>
    </ul>
  </div>
</template>
