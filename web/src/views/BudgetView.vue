<script setup lang="ts">
// The Budget screen (docs/spec/m4-budgets-reports.md#budget-screen): the month's total, the budgets
// in one of two views, and the spending no monthly budget covers. Nested bars list each group with
// its cap bar and its categories' limits under it; sorted by risk puts the group bars on top and
// the category budgets under their status. The view is remembered on the device. The month is in
// the address, the current one left out, and only the current one shows the "today" ticks
// *(agent)*. A spent amount opens the transactions that add up to it.
import { ChevronLeft, ChevronRight, Wallet } from '@lucide/vue'
import { computed, ref, watch } from 'vue'
import { RouterLink, useRoute, useRouter } from 'vue-router'
import { type SavedBudget, useBudgetActuals, useBudgets } from '@/api/budgets'
import { useCategories } from '@/api/categories'
import { useHousehold } from '@/api/household'
import BudgetBar from '@/components/BudgetBar.vue'
import BudgetRow from '@/components/BudgetRow.vue'
import BudgetSheet from '@/components/BudgetSheet.vue'
import Money from '@/components/Money.vue'
import {
  addMonths,
  type BudgetFor,
  capWarningText,
  formatMonth,
  formatWindow,
  type MonthWindow,
  periodText,
} from '@/lib/budgets'
import {
  budgetedGroups,
  byRisk,
  leftOut,
  monthChoices,
  readMonth,
  spentLink,
} from '@/lib/budgetScreen'
import { formatMoney, useFormatting } from '@/lib/format'
import { todayIn } from '@/lib/manual'
import { read, write } from '@/lib/storage'

const route = useRoute()
const router = useRouter()
const household = useHousehold()
const formatting = useFormatting()
const categories = useCategories()
const budgets = useBudgets()

const current = computed(() => {
  const zone = household.data.value?.timezone
  return zone === undefined ? undefined : todayIn(zone).slice(0, 7)
})
const month = computed(() => readMonth(route.query.month) ?? current.value)
const actuals = useBudgetActuals(month)
const data = computed(() => actuals.data.value)
const loadFailure = computed(
  () => (actuals.error.value ?? budgets.error.value ?? household.error.value)?.message,
)

function show(chosen: string) {
  const query = chosen === current.value ? {} : { month: chosen }
  void router.replace({ path: route.path, query })
}
const step = (by: number) => {
  if (month.value !== undefined) show(addMonths(month.value, by))
}
const locale = computed(() => formatting.value.locale)
const choices = computed(() =>
  current.value === undefined || month.value === undefined
    ? []
    : monthChoices(current.value, month.value),
)
const monthName = computed(() =>
  month.value === undefined ? '' : formatMonth(month.value, locale.value),
)
const onCurrent = computed(() => month.value === current.value)

const removed = computed(
  () =>
    new Set(budgets.data.value?.budgets.filter((b) => b.archived_month != null).map((b) => b.id)),
)
const anyBudget = computed(
  () => budgets.data.value?.budgets.some((b) => b.archived_month == null) ?? false,
)

/** `Every 3 months · Jan – Mar 2027`, for a budget over several months. */
function windowLabel(of: {
  budget_id: number
  period_months: number
  progress: { window: MonthWindow }
}) {
  if (of.period_months === 1) return ''
  const budget = budgets.data.value?.budgets.find((b) => b.id === of.budget_id)
  const window = formatWindow(of.progress.window, locale.value)
  return budget ? `${periodText(budget)} · ${window}` : window
}

const groups = computed(() => {
  const shown = month.value
  if (shown === undefined) return []
  const only = { first: shown, last: shown }
  return budgetedGroups(data.value?.groups ?? []).map((group) => {
    const budget = group.budget ?? undefined
    // A cap over several months takes in all its group's spending in its window.
    const whole = budget !== undefined && budget.period_months > 1
    return {
      ...group,
      budget,
      window: budget && windowLabel(budget),
      spentTo: spentLink(
        { group: group.group_id, except: whole ? [] : leftOut(group) },
        whole ? budget.progress.window : only,
      ),
      categories: group.categories.map((category) => ({
        ...category,
        window: windowLabel(category.budget),
        spentTo: spentLink({ category: category.category_id }, category.budget.progress.window),
      })),
    }
  })
})

/** The spending outside the month's total, while there is any. */
const others = computed(() => {
  const shown = month.value
  const of = data.value
  if (shown === undefined || of === undefined) return []
  return [
    {
      label: 'Uncategorized',
      minor: of.uncategorized_minor,
      to: spentLink({ category: 'uncategorized' }, { first: shown, last: shown }),
    },
    { label: 'Not budgeted', minor: of.not_budgeted_minor, to: undefined },
    { label: 'Only in budgets over several months', minor: of.multi_month_minor, to: undefined },
  ].filter((line) => line.minor !== 0)
})

const views = [
  { id: 'nested', label: 'Nested bars' },
  { id: 'risk', label: 'Sorted by risk' },
] as const
type View = (typeof views)[number]['id']
const VIEW_KEY = 'saltcellar.budget-view'
const view = ref<View>(read(VIEW_KEY) === 'risk' ? 'risk' : 'nested')
function arrange(chosen: View) {
  view.value = chosen
  write(VIEW_KEY, chosen)
}

/** Every category budget of the month, by status. */
const sections = computed(() =>
  byRisk(
    groups.value.flatMap((group) =>
      group.categories.map((category) => ({
        ...category,
        groupId: group.group_id,
        groupName: group.name,
        progress: category.budget.progress,
      })),
    ),
  ),
)
const caps = computed(() =>
  groups.value.flatMap((group) => (group.budget ? [{ ...group, budget: group.budget }] : [])),
)

const openFor = ref<BudgetFor>()
const root = ref<HTMLElement>()
/** The button that last opened the form, and its budget. */
let opener: { element: Element | null; id: number } | undefined
const said = ref('')
watch(month, () => {
  said.value = ''
})
function open(target: BudgetFor) {
  said.value = ''
  openFor.value = target
  opener =
    target.kind === 'budget'
      ? { element: globalThis.document.activeElement, id: target.id }
      : undefined
}
/** A save can move its row to another section; focus follows it there. */
function returnFocus(event: Event) {
  if (!opener || opener.element?.isConnected) return
  const row = root.value?.querySelector<HTMLElement>(`[data-budget="${String(opener.id)}"]`)
  if (!row) return
  event.preventDefault()
  row.focus()
}
function saved(result: SavedBudget) {
  const warning = result.cap_warning
  const group = categories.data.value?.groups.find((g) => g.id === warning?.group_id)
  said.value = warning
    ? `Saved. ${capWarningText(warning, group?.name ?? 'A group', formatting.value)}`
    : 'Saved.'
}

const arrow = 'inline-flex size-11 shrink-0 items-center justify-center rounded-md border'
</script>

<template>
  <div ref="root" class="flex flex-col gap-3 p-4 lg:max-w-2xl lg:px-6">
    <div v-if="month" class="flex flex-wrap items-center gap-2">
      <button type="button" :class="arrow" aria-label="Previous month" @click="step(-1)">
        <ChevronLeft class="size-4" aria-hidden="true" />
      </button>
      <select
        aria-label="Month"
        class="min-h-11 rounded-md border px-2"
        :value="month"
        @change="show(($event.target as HTMLSelectElement).value)"
      >
        <option v-for="choice in choices" :key="choice" :value="choice">
          {{ formatMonth(choice, locale) }}
        </option>
      </select>
      <button type="button" :class="arrow" aria-label="Next month" @click="step(1)">
        <ChevronRight class="size-4" aria-hidden="true" />
      </button>
      <button
        v-if="groups.length > 0 && budgets.data.value"
        type="button"
        class="ml-auto min-h-11 rounded-md border px-3 text-sm"
        @click="open({ kind: 'new' })"
      >
        Add budget
      </button>
    </div>

    <p v-if="loadFailure" role="alert" class="text-sm text-destructive">{{ loadFailure }}</p>
    <!-- Always here, so a screen reader hears what arrives in it. -->
    <p role="status" class="text-sm" :class="{ 'sr-only': !said }">{{ said }}</p>
    <p v-if="!(data && budgets.data.value) && !loadFailure" class="text-muted-foreground">
      Loading…
    </p>

    <template v-if="data && budgets.data.value">
      <section v-if="data.total" aria-label="Month total" class="rounded-xl border p-3">
        <h2 class="font-semibold">Total for {{ monthName }}</h2>
        <BudgetBar name="Month total" :progress="data.total" :tick="onCurrent" />
      </section>

      <div
        v-if="groups.length === 0"
        class="flex flex-col items-center gap-3 rounded-xl border p-8 text-center"
      >
        <Wallet class="size-8 text-muted-foreground" aria-hidden="true" />
        <p>{{ anyBudget ? `No budgets in ${monthName}.` : 'No budgets yet.' }}</p>
        <button
          type="button"
          class="min-h-11 rounded-md bg-primary px-3 text-sm font-medium text-primary-foreground"
          @click="open({ kind: 'new' })"
        >
          {{ anyBudget ? 'Add budget' : 'Set your first budget' }}
        </button>
      </div>

      <template v-else>
        <div role="group" aria-label="View" class="flex gap-1 self-start rounded-lg border p-1">
          <button
            v-for="choice in views"
            :key="choice.id"
            type="button"
            class="min-h-11 rounded-md px-3 text-sm lg:min-h-8"
            :class="view === choice.id && 'bg-primary font-medium text-primary-foreground'"
            :aria-pressed="view === choice.id"
            @click="arrange(choice.id)"
          >
            {{ choice.label }}
          </button>
        </div>

        <ul v-if="view === 'nested'" aria-label="Budget groups" class="flex flex-col gap-3">
          <li v-for="group in groups" :key="group.group_id" class="rounded-xl border">
            <BudgetRow
              :name="group.name"
              heading="h2"
              :mark="group.group_id"
              :hidden="group.hidden"
              :budget="group.budget?.budget_id"
              :removed="!!group.budget && removed.has(group.budget.budget_id)"
              :window="group.window"
              :progress="group.budget?.progress"
              :tick="onCurrent"
              :spent-to="group.spentTo"
              @open="group.budget && open({ kind: 'budget', id: group.budget.budget_id })"
            >
              <p class="text-sm">
                <RouterLink
                  :to="group.spentTo"
                  class="relative z-10 -my-2 inline-flex min-h-11 items-center underline underline-offset-4 lg:my-0 lg:min-h-0"
                  :aria-label="`${formatMoney(group.month_spent_minor, formatting)} spent on ${group.name}: show transactions`"
                >
                  <Money :minor="group.month_spent_minor" />
                </RouterLink>
                <span class="text-muted-foreground"> spent, no group budget</span>
              </p>
            </BudgetRow>
            <ul
              v-if="group.categories.length > 0"
              :aria-label="`${group.name} categories`"
              class="divide-y border-t pl-4"
            >
              <li v-for="category in group.categories" :key="category.category_id" class="border-l">
                <BudgetRow
                  :name="category.name"
                  heading="h3"
                  :hidden="category.hidden"
                  :budget="category.budget.budget_id"
                  :removed="removed.has(category.budget.budget_id)"
                  :window="category.window"
                  :progress="category.budget.progress"
                  :tick="onCurrent"
                  :spent-to="category.spentTo"
                  @open="open({ kind: 'budget', id: category.budget.budget_id })"
                />
              </li>
            </ul>
          </li>
        </ul>

        <template v-else>
          <section v-if="caps.length > 0" aria-label="Group budgets" class="rounded-xl border">
            <h2 class="sr-only">Group budgets</h2>
            <ul class="divide-y">
              <li v-for="group in caps" :key="group.group_id">
                <BudgetRow
                  :name="group.name"
                  heading="h3"
                  :mark="group.group_id"
                  :hidden="group.hidden"
                  :budget="group.budget.budget_id"
                  :removed="removed.has(group.budget.budget_id)"
                  :window="group.window"
                  :progress="group.budget.progress"
                  :tick="onCurrent"
                  :spent-to="group.spentTo"
                  @open="open({ kind: 'budget', id: group.budget.budget_id })"
                />
              </li>
            </ul>
          </section>
          <section v-for="section in sections" :key="section.status" :aria-label="section.label">
            <h2 class="mb-1 font-semibold">{{ section.label }}</h2>
            <ul class="divide-y rounded-xl border">
              <li v-for="row in section.rows" :key="row.category_id">
                <BudgetRow
                  :name="row.name"
                  heading="h3"
                  :mark="row.groupId"
                  :under="row.groupName"
                  :hidden="row.hidden"
                  :budget="row.budget.budget_id"
                  :removed="removed.has(row.budget.budget_id)"
                  :window="row.window"
                  :progress="row.progress"
                  :tick="onCurrent"
                  :spent-to="row.spentTo"
                  @open="open({ kind: 'budget', id: row.budget.budget_id })"
                />
              </li>
            </ul>
          </section>
        </template>
      </template>

      <ul v-if="others.length > 0" aria-label="Other spending" class="divide-y rounded-xl border">
        <li v-for="line in others" :key="line.label" class="flex items-center gap-3 px-3 py-1">
          <span class="min-w-0 flex-1">{{ line.label }}</span>
          <RouterLink
            v-if="line.to"
            :to="line.to"
            class="inline-flex min-h-11 items-center underline underline-offset-4 lg:min-h-0"
            :aria-label="`${formatMoney(line.minor, formatting)} ${line.label}: show transactions`"
          >
            <Money :minor="line.minor" />
          </RouterLink>
          <span v-else class="inline-flex min-h-11 items-center lg:min-h-0">
            <Money :minor="line.minor" />
          </span>
        </li>
      </ul>
    </template>

    <BudgetSheet
      :open-for="openFor"
      :month="month"
      @close="openFor = undefined"
      @saved="saved"
      @return-focus="returnFocus"
    />
  </div>
</template>
