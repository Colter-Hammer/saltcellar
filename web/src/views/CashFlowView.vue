<script setup lang="ts">
// The Cash flow report (docs/spec/m4-budgets-reports.md#reports): monthly Income, Spending, Saved
// and Left over as a chart and a table whose months open to their parts. The period is in the
// address; the default is left out *(agent)*.
import { ChevronDown } from '@lucide/vue'
import { computed, defineAsyncComponent, defineComponent, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { useHousehold } from '@/api/household'
import { type CashFlowMonth, useCashFlowReport } from '@/api/reports'
import Money from '@/components/Money.vue'
import PeriodPicker from '@/components/PeriodPicker.vue'
import { formatMonth } from '@/lib/budgets'
import { hasParts, isEmptyReport } from '@/lib/cashFlow'
import { useFormatting } from '@/lib/format'
import { todayIn } from '@/lib/manual'
import { type PeriodChoice, periodDays, periodQuery, readPeriod } from '@/lib/period'

type CashFlowChartComponent = (typeof import('@/components/CashFlowChart.vue'))['default']

const chartFailed = ref(false)
const EmptyChart = defineComponent({ render: () => null }) as unknown as CashFlowChartComponent
const CashFlowChart = defineAsyncComponent<CashFlowChartComponent>(async () => {
  try {
    return (await import('@/components/CashFlowChart.vue')).default
  } catch {
    chartFailed.value = true
    return EmptyChart
  }
})

const route = useRoute()
const router = useRouter()
const household = useHousehold()
const formatting = useFormatting()

const choice = computed(() => readPeriod(route.query, 'last_6_months'))
const days = computed(() => {
  const zone = household.data.value?.timezone
  return zone === undefined ? undefined : periodDays(choice.value, todayIn(zone))
})
const report = useCashFlowReport(days)
const data = computed(() => (days.value ? report.data.value : undefined))
const loadFailure = computed(() => (report.error.value ?? household.error.value)?.message)
/** A custom period that can't be asked for yet, and why. */
const unfinished = computed(() => {
  const { period, from, to } = choice.value
  if (period !== 'custom') return undefined
  if (from === undefined || to === undefined) return 'Pick the first and the last day.'
  return from > to ? 'The first day has to be on or before the last.' : undefined
})

const months = computed(() => data.value?.months ?? [])
const empty = computed(() => data.value !== undefined && isEmptyReport(months.value))
const newestFirst = computed(() => [...months.value].reverse())
const locale = computed(() => formatting.value.locale)
const currentMonth = computed(() => {
  const zone = household.data.value?.timezone
  return zone === undefined ? undefined : todayIn(zone).slice(0, 7)
})

function monthTitle(month: string) {
  const name = formatMonth(month, locale.value)
  return month === currentMonth.value ? `${name} so far` : name
}

const openMonths = ref(new Set<string>())
function toggle(month: string) {
  const next = new Set(openMonths.value)
  if (next.has(month)) next.delete(month)
  else next.add(month)
  openMonths.value = next
}
function partsId(month: string) {
  return `cash-flow-parts-${month}`
}
function hasUncategorized(month: CashFlowMonth) {
  return month.uncategorized_minor != null && month.uncategorized_minor !== 0
}

function show(chosen: PeriodChoice) {
  void router.replace({ path: route.path, query: periodQuery(chosen, 'last_6_months') })
}
</script>

<template>
  <div class="flex max-w-full flex-col gap-3 p-4 lg:max-w-3xl lg:px-6">
    <PeriodPicker :choice="choice" :days="days" @change="show" />

    <p v-if="loadFailure" role="alert" class="text-sm text-destructive">{{ loadFailure }}</p>
    <p v-else-if="unfinished" role="status" class="text-sm">{{ unfinished }}</p>
    <p v-else-if="!data" class="text-muted-foreground">Loading…</p>

    <template v-if="data">
      <p v-if="empty" class="rounded-xl border p-8 text-center">
        No money in or out in this period.
      </p>
      <template v-else>
        <div v-if="!chartFailed" data-testid="cash-flow-chart-slot" class="h-64">
          <CashFlowChart :months="data.months" />
        </div>

        <table role="table" class="w-full max-lg:block">
          <caption class="sr-only">
            Cash flow by month
          </caption>
          <thead role="rowgroup" class="text-left text-muted-foreground max-lg:hidden">
            <tr role="row" class="border-b">
              <th scope="col" role="columnheader" class="py-2 pr-3 font-medium">Month</th>
              <th scope="col" role="columnheader" class="py-2 pl-3 text-right font-medium">
                Income
              </th>
              <th scope="col" role="columnheader" class="py-2 pl-3 text-right font-medium">
                Spending
              </th>
              <th scope="col" role="columnheader" class="py-2 pl-3 text-right font-medium">
                Saved
              </th>
              <th scope="col" role="columnheader" class="py-2 pl-3 text-right font-medium">
                Left over
              </th>
            </tr>
          </thead>
          <tbody role="rowgroup" class="max-lg:block lg:divide-y">
            <template v-for="month in newestFirst" :key="month.month">
              <tr role="row" class="max-lg:block max-lg:border-b max-lg:py-2 lg:align-top">
                <th
                  scope="row"
                  role="rowheader"
                  class="py-2 pr-3 text-left align-top font-normal max-lg:block max-lg:pt-1"
                >
                  <h2 class="font-medium">
                    <button
                      v-if="hasParts(month)"
                      type="button"
                      :aria-expanded="openMonths.has(month.month)"
                      :aria-controls="partsId(month.month)"
                      class="flex min-h-11 w-full items-center gap-1 text-left lg:min-h-0"
                      @click="toggle(month.month)"
                    >
                      <span class="whitespace-nowrap">{{ monthTitle(month.month) }}</span>
                      <ChevronDown
                        class="size-4 shrink-0 text-muted-foreground"
                        :class="openMonths.has(month.month) && 'rotate-180'"
                        aria-hidden="true"
                      />
                    </button>
                    <span v-else class="whitespace-nowrap">{{ monthTitle(month.month) }}</span>
                  </h2>
                </th>
                <td
                  role="cell"
                  class="py-2 pl-3 text-right tabular-nums max-lg:flex max-lg:items-baseline max-lg:justify-between max-lg:gap-3 max-lg:pl-0 max-lg:text-left"
                >
                  <span class="text-muted-foreground lg:hidden">Income</span>
                  <Money :minor="month.income_minor" />
                </td>
                <td
                  role="cell"
                  class="py-2 pl-3 text-right tabular-nums max-lg:flex max-lg:items-baseline max-lg:justify-between max-lg:gap-3 max-lg:pl-0 max-lg:text-left"
                >
                  <span class="text-muted-foreground lg:hidden">Spending</span>
                  <Money :minor="month.spending_minor" />
                </td>
                <td
                  role="cell"
                  class="py-2 pl-3 text-right tabular-nums max-lg:flex max-lg:items-start max-lg:justify-between max-lg:gap-3 max-lg:pl-0 max-lg:text-left"
                >
                  <span class="text-muted-foreground lg:hidden">Saved</span>
                  <span class="flex flex-col items-end">
                    <Money :minor="month.saved_minor" />
                    <span
                      v-if="month.saved_minor < 0"
                      class="whitespace-nowrap text-sm text-muted-foreground"
                    >
                      Taken out of savings
                    </span>
                  </span>
                </td>
                <td
                  role="cell"
                  class="py-2 pl-3 text-right tabular-nums max-lg:flex max-lg:items-start max-lg:justify-between max-lg:gap-3 max-lg:pl-0 max-lg:text-left"
                >
                  <span class="text-muted-foreground lg:hidden">Left over</span>
                  <span class="flex flex-col items-end">
                    <Money :minor="month.left_over_minor" />
                    <span
                      v-if="month.left_over_minor < 0"
                      class="whitespace-nowrap text-sm text-muted-foreground"
                    >
                      More out than in
                    </span>
                  </span>
                </td>
              </tr>
              <tr
                v-if="openMonths.has(month.month)"
                :id="partsId(month.month)"
                role="row"
                class="max-lg:block"
              >
                <td role="cell" colspan="5" class="pt-2 pb-3 max-lg:block max-lg:pb-4">
                  <div class="flex flex-col gap-3 rounded-xl border p-3">
                    <section v-if="month.income_categories.length > 0" class="flex flex-col gap-1">
                      <h3 class="font-medium">Income</h3>
                      <ul class="flex flex-col gap-1">
                        <li
                          v-for="category in month.income_categories"
                          :key="category.category_id"
                          class="flex items-baseline justify-between gap-3"
                        >
                          <span class="min-w-0 break-words">{{ category.name }}</span>
                          <Money :minor="category.amount_minor" />
                        </li>
                      </ul>
                    </section>
                    <section
                      v-if="month.spending_groups.length > 0 || hasUncategorized(month)"
                      class="flex flex-col gap-1"
                    >
                      <h3 class="font-medium">Spending</h3>
                      <ul class="flex flex-col gap-1">
                        <li
                          v-for="group in month.spending_groups"
                          :key="group.group_id"
                          class="flex items-baseline justify-between gap-3"
                        >
                          <span class="min-w-0 break-words">{{ group.name }}</span>
                          <Money :minor="group.spent_minor" />
                        </li>
                        <li
                          v-if="hasUncategorized(month)"
                          class="flex items-baseline justify-between gap-3"
                        >
                          <span>Uncategorized</span>
                          <Money :minor="month.uncategorized_minor ?? 0" />
                        </li>
                      </ul>
                    </section>
                  </div>
                </td>
              </tr>
            </template>
          </tbody>
        </table>
      </template>
    </template>
  </div>
</template>
