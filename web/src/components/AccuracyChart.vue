<script setup lang="ts">
// Overall accuracy by month (docs/spec/m3-categorization-review.md#accuracy): one line, a point per
// month, the nearest one's numbers on hover or tap, and all of them as a table.
import { computed, ref } from 'vue'
import type { AccuracyMonth } from '@/api/accuracy'
import { accuracyChart, formatMonth, formatShare, nearestPoint } from '@/lib/accuracy'
import { useFormatting } from '@/lib/format'

const props = defineProps<{
  /** Oldest first; at least one. */
  months: readonly AccuracyMonth[]
}>()

const formatting = useFormatting()
const locale = computed(() => formatting.value.locale)
const chart = computed(() => accuracyChart(props.months))
const line = computed(() =>
  chart.value.points.map(({ x, y }) => `${String(x)},${String(y)}`).join(' '),
)
const ticks = computed(() => [100, (100 + chart.value.floor) / 2, chart.value.floor])
/** The month whose numbers show. */
const shown = ref<string>()
const said = computed(() => {
  const point = chart.value.points.find(({ month }) => month.month === shown.value)
  return point ? words(point.month) : undefined
})

function pick(event: PointerEvent) {
  const plot = event.currentTarget
  if (!(plot instanceof HTMLElement)) return
  const { left, width } = plot.getBoundingClientRect()
  shown.value = nearestPoint(chart.value.points, ((event.clientX - left) / width) * 100)?.month
    .month
}

/** A finger lifted leaves too: what it tapped stays. */
function leave(event: PointerEvent) {
  if (event.pointerType === 'mouse') shown.value = undefined
}

function words(month: AccuracyMonth): string {
  const right = month.applied - month.changed
  return `${formatMonth(month.month, locale.value)}: ${formatShare(right, month.applied, locale.value)}, ${String(right)} of ${String(month.applied)} not changed`
}
</script>

<template>
  <figure class="flex flex-col gap-2">
    <!-- Holds its line, so the chart doesn't jump. -->
    <p class="min-h-5 text-sm text-muted-foreground tabular-nums">
      {{ said ?? 'Point at a month for its numbers.' }}
    </p>
    <div class="mt-2 flex gap-3">
      <div
        aria-hidden="true"
        class="relative w-10 text-right text-xs text-muted-foreground tabular-nums"
      >
        <span
          v-for="(tick, at) in ticks"
          :key="tick"
          class="absolute right-0 -translate-y-1/2"
          :style="{ top: `${at * 50}%` }"
          >{{ formatShare(tick, 100, locale) }}</span
        >
      </div>
      <!-- The whole plot picks, so any number of months can be hit; the table is there for keys. -->
      <div
        data-plot
        aria-hidden="true"
        class="relative mx-4 h-40 flex-1"
        @pointermove="pick"
        @pointerdown="pick"
        @pointerleave="leave"
      >
        <svg
          viewBox="0 0 100 100"
          preserveAspectRatio="none"
          class="absolute inset-0 size-full overflow-visible"
        >
          <line
            v-for="at in [0, 50, 100]"
            :key="at"
            x1="0"
            x2="100"
            :y1="at"
            :y2="at"
            class="stroke-border"
            vector-effect="non-scaling-stroke"
          />
          <polyline
            :points="line"
            fill="none"
            stroke-width="2"
            stroke-linejoin="round"
            class="stroke-primary"
            vector-effect="non-scaling-stroke"
          />
        </svg>
        <span
          v-for="point in chart.points"
          :key="point.month.month"
          class="absolute size-2.5 -translate-1/2 rounded-full bg-primary ring-2 ring-background"
          :class="{ 'size-3.5': point.month.month === shown }"
          :style="{ left: `${point.x}%`, top: `${point.y}%` }"
        />
      </div>
    </div>
    <div
      aria-hidden="true"
      class="ml-17 mr-4 flex justify-between text-xs text-muted-foreground"
      :class="{ 'justify-center': months.length === 1 }"
    >
      <span>{{ formatMonth(months[0]?.month ?? '', locale) }}</span>
      <span v-if="months.length > 1">{{ formatMonth(months.at(-1)?.month ?? '', locale) }}</span>
    </div>
    <details class="text-sm">
      <summary class="flex min-h-11 cursor-pointer items-center underline lg:min-h-8">
        Show as a table
      </summary>
      <table class="w-full tabular-nums">
        <thead class="text-left text-muted-foreground">
          <tr>
            <th scope="col" class="py-1 font-normal">Month</th>
            <th scope="col" class="py-1 text-right font-normal">Categorized</th>
            <th scope="col" class="py-1 text-right font-normal">Changed</th>
            <th scope="col" class="py-1 text-right font-normal">Accuracy</th>
          </tr>
        </thead>
        <tbody class="divide-y">
          <tr v-for="{ month, right } in [...chart.points].reverse()" :key="month.month">
            <th scope="row" class="py-1 text-left font-normal">
              {{ formatMonth(month.month, locale) }}
            </th>
            <td class="py-1 text-right">{{ month.applied }}</td>
            <td class="py-1 text-right">{{ month.changed }}</td>
            <td class="py-1 text-right">{{ formatShare(right, month.applied, locale) }}</td>
          </tr>
        </tbody>
      </table>
    </details>
  </figure>
</template>
