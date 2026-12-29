<script setup lang="ts">
// The Spending report (docs/spec/m4-budgets-reports.md#reports): the period's spending by group,
// ranked, Uncategorized among them. A group opens its categories and a category its transactions.
// The period and the open group are in the address *(agent)*.
import { ChevronLeft, ChevronRight } from '@lucide/vue'
import { computed, defineAsyncComponent, defineComponent, ref } from 'vue'
import { RouterLink, useRoute, useRouter } from 'vue-router'
import { useCategories } from '@/api/categories'
import { useHousehold } from '@/api/household'
import { useSpendingReport } from '@/api/reports'
import GroupMark from '@/components/GroupMark.vue'
import Money from '@/components/Money.vue'
import PeriodPicker from '@/components/PeriodPicker.vue'
import { spentBetween } from '@/lib/budgetScreen'
import { formatDate, useFormatting } from '@/lib/format'
import { todayIn } from '@/lib/manual'
import { type PeriodChoice, periodDays, periodQuery, readPeriod } from '@/lib/period'
import {
  categoryRows,
  formatShare,
  groupRows,
  positiveRows,
  readGroup,
  type SpendingRow,
} from '@/lib/spending'

type SpendingDonutComponent = (typeof import('@/components/SpendingDonut.vue'))['default']

const donutFailed = ref(false)
const EmptyDonut = defineComponent({ render: () => null }) as unknown as SpendingDonutComponent
const SpendingDonut = defineAsyncComponent<SpendingDonutComponent>(async () => {
  try {
    return (await import('@/components/SpendingDonut.vue')).default
  } catch {
    donutFailed.value = true
    return EmptyDonut
  }
})

const route = useRoute()
const router = useRouter()
const household = useHousehold()
const formatting = useFormatting()
const categories = useCategories()

const choice = computed(() => readPeriod(route.query))
const days = computed(() => {
  const zone = household.data.value?.timezone
  return zone === undefined ? undefined : periodDays(choice.value, todayIn(zone))
})
const report = useSpendingReport(days)
const data = computed(() => (days.value ? report.data.value : undefined))
const loadFailure = computed(() => (report.error.value ?? household.error.value)?.message)
/** A custom period that can't be asked for yet, and why. */
const unfinished = computed(() => {
  const { period, from, to } = choice.value
  if (period !== 'custom') return undefined
  if (from === undefined || to === undefined) return 'Pick the first and the last day.'
  return from > to ? 'The first day has to be on or before the last.' : undefined
})

const groupId = computed(() => readGroup(route.query.group))
const group = computed(() => data.value?.groups.find((g) => g.group_id === groupId.value))
/** The open group's name, which the report only gives while the group has lines. */
const groupName = computed(
  () =>
    group.value?.name ??
    categories.data.value?.groups.find((g) => g.id === groupId.value)?.name ??
    'This group',
)
const at = (query: Record<string, string>) => ({ path: route.path, query })
const allGroups = computed(() => at(periodQuery(choice.value)))
function show(chosen: PeriodChoice) {
  const open = groupId.value === undefined ? {} : { group: String(groupId.value) }
  void router.replace(at({ ...periodQuery(chosen), ...open }))
}

function linkFor(row: SpendingRow) {
  const range = days.value
  if (range === undefined) return allGroups.value
  if (row.id === null) return spentBetween({ category: 'uncategorized' }, range)
  if (groupId.value !== undefined) return spentBetween({ category: row.id }, range)
  return at({ ...periodQuery(choice.value), group: String(row.id) })
}

const rows = computed(() => {
  if (data.value === undefined) return []
  if (groupId.value === undefined) return groupRows(data.value)
  return group.value ? categoryRows(group.value) : []
})
const total = computed(() =>
  groupId.value === undefined ? data.value?.total_minor : (group.value?.spent_minor ?? 0),
)
const slices = computed(() => positiveRows(rows.value))
const donutShown = computed(() => groupId.value === undefined && slices.value.length > 0)
const categoryGroups = computed(() => categories.data.value?.groups)
const categoriesFailed = computed(
  () => categories.isError.value && categoryGroups.value === undefined,
)
function visit(row: SpendingRow) {
  void router.push(linkFor(row))
}
const span = computed(() => {
  const range = days.value
  if (range === undefined) return ''
  const day = (date: string) => formatDate(date, formatting.value)
  return `${day(range.from)} – ${day(range.to)}`
})
</script>

<template>
  <div class="flex flex-col gap-3 p-4 lg:max-w-2xl lg:px-6">
    <PeriodPicker :choice="choice" :days="days" @change="show" />

    <p v-if="loadFailure" role="alert" class="text-sm text-destructive">{{ loadFailure }}</p>
    <p v-else-if="unfinished" role="status" class="text-sm">{{ unfinished }}</p>
    <p v-else-if="!data" class="text-muted-foreground">Loading…</p>

    <template v-if="data">
      <RouterLink
        v-if="groupId !== undefined"
        :to="allGroups"
        class="inline-flex min-h-11 items-center gap-1 self-start text-sm underline underline-offset-4"
      >
        <ChevronLeft class="size-4" aria-hidden="true" />
        All groups
      </RouterLink>

      <section aria-label="Total" class="rounded-xl border p-3">
        <h2 class="flex items-center gap-2 font-semibold">
          <GroupMark v-if="groupId !== undefined" :group="groupId" />
          {{ groupId === undefined ? 'Total spent' : groupName }}
        </h2>
        <p class="text-2xl"><Money :minor="total ?? 0" /></p>
        <p class="text-sm text-muted-foreground">{{ span }}</p>
      </section>

      <div
        v-if="donutShown && !categoriesFailed && !donutFailed"
        data-testid="spending-donut-slot"
        class="h-56"
      >
        <SpendingDonut v-if="categoryGroups" :rows="rows" :groups="categoryGroups" @pick="visit" />
      </div>

      <p v-if="rows.length === 0" class="rounded-xl border p-8 text-center">
        {{ groupId === undefined ? 'No spending in this period.' : 'No spending in this group.' }}
      </p>
      <ul
        v-else
        :aria-label="group ? `${group.name} categories` : 'Spending by group'"
        class="divide-y rounded-xl border"
      >
        <li v-for="row in rows" :key="row.id ?? 'uncategorized'">
          <RouterLink :to="linkFor(row)" class="flex min-h-14 items-center gap-3 px-3 py-2">
            <GroupMark v-if="!group && row.id !== null" :group="row.id" />
            <span class="min-w-0 flex-1 break-words">{{ row.name }}</span>
            <span class="flex flex-col items-end">
              <Money :minor="row.minor" />
              <span class="text-sm text-muted-foreground">
                {{
                  row.share === null
                    ? row.minor < 0
                      ? 'Net money in'
                      : ''
                    : formatShare(row.share, formatting.locale)
                }}
              </span>
            </span>
            <ChevronRight class="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
          </RouterLink>
        </li>
      </ul>
    </template>
  </div>
</template>
