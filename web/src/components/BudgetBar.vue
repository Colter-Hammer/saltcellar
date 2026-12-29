<script setup lang="ts">
// One budget's bar (docs/spec/m4-budgets-reports.md#budget-screen), for the Budget screen and
// Overview: what was spent of the target, the status as an icon and words, and the bar, colored by
// the share spent (docs/spec/visual-system.md#budget-bars-milestone-4), with the "today" tick where
// asked. The bar is a meter that says all of it to a screen reader. The spent amount links to where
// `spentTo` says, above anything its row stretches over itself.
import { CircleAlert, CircleCheck, TrendingUp, TriangleAlert } from '@lucide/vue'
import { computed } from 'vue'
import { type RouteLocationRaw, RouterLink } from 'vue-router'
import type { BudgetProgress } from '@/api/budgets'
import Money from '@/components/Money.vue'
import { type BarStatus, barStatus, filled } from '@/lib/budgetScreen'
import { formatMoney, useFormatting } from '@/lib/format'

const props = defineProps<{
  /** What the budget is for. */
  name: string
  progress: BudgetProgress
  /** Whether to mark how much of the window has passed. */
  tick?: boolean
  spentTo?: RouteLocationRaw | undefined
}>()

const formatting = useFormatting()
const statuses = computed(() => barStatus(props.progress, formatting.value))
const money = (minor: number) => formatMoney(minor, formatting.value)
const passed = computed(() => Math.round(props.progress.elapsed_share * 100))
/** A meter's range can't be empty, as a zero target's would be. */
const max = computed(() => Math.max(1, props.progress.target_minor))
const said = computed(() =>
  [
    `${money(props.progress.spent_minor)} spent of ${money(props.progress.target_minor)}`,
    ...statuses.value.map((s) => s.words),
    ...(props.tick ? [`${String(passed.value)}% of the time has passed`] : []),
  ].join(', '),
)

const icons = {
  over: CircleAlert,
  near_limit: TriangleAlert,
  ahead: TrendingUp,
  on_track: CircleCheck,
}
const tones: Record<BarStatus['kind'], string> = {
  over: 'text-over-budget',
  near_limit: 'text-near-limit',
  ahead: 'text-foreground',
  on_track: 'text-muted-foreground',
}
const fills = { accent: 'bg-primary', near_limit: 'bg-near-limit', over: 'bg-over-budget' }
</script>

<template>
  <div class="flex flex-col gap-1">
    <div class="flex flex-wrap items-center justify-between gap-x-3 text-sm">
      <p>
        <RouterLink
          v-if="spentTo"
          :to="spentTo"
          class="relative z-10 -my-2 inline-flex min-h-11 items-center underline underline-offset-4 lg:my-0 lg:min-h-0"
          :aria-label="`${money(progress.spent_minor)} spent on ${name}: show transactions`"
        >
          <Money :minor="progress.spent_minor" />
        </RouterLink>
        <Money v-else :minor="progress.spent_minor" />
        <span class="text-muted-foreground"> of </span>
        <Money :minor="progress.target_minor" />
      </p>
      <p class="flex flex-wrap items-center gap-x-3">
        <span
          v-for="status in statuses"
          :key="status.kind"
          class="inline-flex items-center gap-1"
          :class="tones[status.kind]"
        >
          <component :is="icons[status.kind]" class="size-4 shrink-0" aria-hidden="true" />
          {{ status.words }}
        </span>
      </p>
    </div>
    <div
      role="meter"
      :aria-label="`${name} budget`"
      aria-valuemin="0"
      :aria-valuemax="max"
      :aria-valuenow="Math.min(max, Math.max(0, progress.spent_minor))"
      :aria-valuetext="said"
      class="relative h-2 rounded-full bg-muted"
    >
      <div
        class="h-full rounded-full"
        :class="fills[progress.color]"
        :style="{ width: `${String(filled(progress) * 100)}%` }"
        data-testid="fill"
      />
      <span
        v-if="tick"
        aria-hidden="true"
        class="absolute -top-1 h-4 w-0.5 -translate-x-1/2 bg-foreground"
        :style="{ left: `${String(progress.elapsed_share * 100)}%` }"
        data-testid="today"
      />
    </div>
  </div>
</template>
