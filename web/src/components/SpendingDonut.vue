<script setup lang="ts">
// The Spending report's donut (docs/spec/m4-budgets-reports.md#reports): the rows that spent
// something, in the groups' own colors. Decorative; the ranked list beside it is the accessible
// version, and a tap on a slice opens that row's destination.
import { PieChart } from 'echarts/charts'
import { use } from 'echarts/core'
import type { ECElementEvent } from 'echarts/core'
import { CanvasRenderer } from 'echarts/renderers'
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import VChart from 'vue-echarts'
import type { CategoryGroup } from '@/api/categories'
import { groupLooks } from '@/lib/groups'
import { positiveRows, type SpendingRow } from '@/lib/spending'
import { useEchartsTheme } from '@/theme/echarts'

use([PieChart, CanvasRenderer])

const props = defineProps<{
  /** The report's ranked rows; only those that spent something get a slice. */
  rows: readonly SpendingRow[]
  /** Every group, hidden ones included, for each group's color. */
  groups: readonly CategoryGroup[]
}>()
const emit = defineEmits<{ pick: [row: SpendingRow] }>()

const slices = computed(() => positiveRows(props.rows))
const hasRefund = computed(() => props.rows.some((row) => row.minor < 0))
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

const option = computed(() => {
  const looks = groupLooks(props.groups).byGroup
  const data = slices.value.map((row) => {
    const css = row.id === null ? undefined : looks.get(row.id)?.color
    return {
      name: row.name,
      value: row.minor,
      itemStyle: { color: color(css ?? 'var(--muted-foreground)') },
    }
  })
  return {
    animation: !reducedMotion.value,
    series: [
      {
        type: 'pie' as const,
        radius: ['60%', '90%'],
        startAngle: 90,
        clockwise: true,
        minAngle: 3,
        cursor: 'pointer',
        label: { show: false },
        labelLine: { show: false },
        emphasis: { label: { show: false }, labelLine: { show: false }, scale: false },
        itemStyle: {
          borderColor: color('var(--background)'),
          borderWidth: 2,
        },
        data,
      },
    ],
  }
})

function pick(event: ECElementEvent) {
  const native = event.event?.event
  if (native?.cancelable === true) native.preventDefault()
  const row = slices.value[event.dataIndex]
  if (row !== undefined) emit('pick', row)
}
</script>

<template>
  <div class="flex h-full flex-col">
    <div aria-hidden="true" data-testid="spending-donut" class="min-h-0 flex-1">
      <VChart class="size-full" :option="option" :theme="theme" autoresize @click="pick" />
    </div>
    <p v-if="hasRefund" class="pt-1 text-sm text-muted-foreground">
      Anything with net money in has no slice.
    </p>
  </div>
</template>
