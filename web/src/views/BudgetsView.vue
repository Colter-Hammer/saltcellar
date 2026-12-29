<script setup lang="ts">
// Settings › Budgets (docs/spec/m4-budgets-reports.md#budget-setup): the active budgets, in the
// categories' order, each with its period and the target of this month's window, or of the one to
// come or gone by *(agent)*. Add opens the setup form, as does a budget's Change. Remove asks
// first, then archives: past months keep the budget. Cap warnings show above the list.
import { TriangleAlert, Wallet } from '@lucide/vue'
import { computed, nextTick, ref, useTemplateRef } from 'vue'
import { type Budget, type SavedBudget, useBudgetEdits, useBudgets } from '@/api/budgets'
import { useCategories } from '@/api/categories'
import BudgetSheet from '@/components/BudgetSheet.vue'
import GroupMark from '@/components/GroupMark.vue'
import Money from '@/components/Money.vue'
import {
  type BudgetFor,
  capWarningText,
  formatMonth,
  formatWindow,
  periodText,
  standing,
  subjectOf,
} from '@/lib/budgets'
import { useFormatting } from '@/lib/format'

const budgets = useBudgets()
const categories = useCategories()
const formatting = useFormatting()
const edits = useBudgetEdits()

const groups = computed(() => categories.data.value?.groups ?? [])
const groupName = (id: number) => groups.value.find((g) => g.id === id)?.name ?? 'A group'
const month = computed(() => budgets.data.value?.month ?? '')
const loaded = computed(
  () => budgets.data.value !== undefined && categories.data.value !== undefined,
)
const loadFailure = computed(() => (budgets.error.value ?? categories.error.value)?.message)

/** The active budgets: each group's own, then its categories', in the categories' order. */
const rows = computed(() => {
  const active = (budgets.data.value?.budgets ?? []).filter((b) => b.archived_month == null)
  const order = new Map(
    groups.value
      .flatMap((g) => [
        `group:${String(g.id)}`,
        ...g.categories.map((c) => `category:${String(c.id)}`),
      ])
      .map((key, index) => [key, index]),
  )
  const key = (b: Budget) => `${subjectOf(b).kind}:${String(subjectOf(b).id)}`
  return active
    .toSorted(
      (a, b) =>
        (order.get(key(a)) ?? order.size) - (order.get(key(b)) ?? order.size) ||
        a.start_month.localeCompare(b.start_month),
    )
    .map((budget) => {
      const { window, target, when } = standing(budget, month.value)
      const locale = formatting.value.locale
      const forGroup = budget.category_id == null
      const name = forGroup
        ? groupName(budget.group_id)
        : (groups.value.flatMap((g) => g.categories).find((c) => c.id === budget.category_id)
            ?.name ?? 'A category')
      const windowText =
        when === 'later'
          ? `Starts ${formatMonth(window.first, locale)}`
          : when === 'ended'
            ? `Ended ${formatMonth(window.last, locale)}`
            : budget.period_months > 1
              ? formatWindow(window, locale)
              : ''
      return {
        id: budget.id,
        groupId: budget.group_id,
        name,
        under: forGroup ? 'Whole group' : groupName(budget.group_id),
        details: [periodText(budget), windowText].filter(Boolean).join(' · '),
        target,
      }
    })
})

const said = ref('')
// Not the one the last save just said.
const warnings = computed(() =>
  (budgets.data.value?.cap_warnings ?? [])
    .map((warning) => capWarningText(warning, groupName(warning.group_id), formatting.value))
    .filter((warning) => !said.value.includes(warning)),
)

const openFor = ref<BudgetFor>()
const asking = ref<number>()
const status = useTemplateRef<HTMLParagraphElement>('status')
const list = useTemplateRef<HTMLUListElement>('list')

function open(target: BudgetFor) {
  said.value = ''
  asking.value = undefined
  openFor.value = target
}

function saved(result: SavedBudget) {
  const warning = result.cap_warning
  said.value = warning
    ? `Saved. ${capWarningText(warning, groupName(warning.group_id), formatting.value)}`
    : 'Saved.'
}

async function focusOn(selector: string) {
  await nextTick()
  list.value?.querySelector<HTMLElement>(selector)?.focus()
}

function ask(id: number) {
  said.value = ''
  edits.remove.reset()
  asking.value = id
  return focusOn('[role="alertdialog"]')
}

function cancel(id: number) {
  asking.value = undefined
  return focusOn(`[data-remove="${String(id)}"]`)
}

async function remove(id: number, name: string) {
  try {
    await edits.remove.mutateAsync(id)
  } catch {
    // Shown beside the question.
    return
  }
  asking.value = undefined
  said.value = `Removed the ${name} budget.`
  await nextTick()
  status.value?.focus()
}
</script>

<template>
  <div class="flex flex-col gap-3 p-4 lg:max-w-2xl lg:px-6">
    <div class="flex items-center justify-between gap-3">
      <p class="text-sm text-muted-foreground">Spending targets. Removing one keeps its history.</p>
      <button
        v-if="loaded"
        type="button"
        class="shrink-0 rounded-md bg-primary px-3 py-2 text-sm font-medium text-primary-foreground"
        @click="open({ kind: 'new' })"
      >
        Add budget
      </button>
    </div>
    <p v-if="loadFailure" role="alert" class="text-sm text-destructive">{{ loadFailure }}</p>
    <!-- Always here, so a screen reader hears what arrives in it. -->
    <p ref="status" role="status" tabindex="-1" class="text-sm" :class="{ 'sr-only': !said }">
      {{ said }}
    </p>
    <ul v-if="warnings.length > 0" aria-label="Cap warnings" class="flex flex-col gap-1 text-sm">
      <li v-for="warning in warnings" :key="warning" class="flex items-start gap-2 text-near-limit">
        <TriangleAlert class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
        {{ warning }}
      </li>
    </ul>

    <div
      v-if="loaded && rows.length === 0"
      class="flex flex-col items-center gap-2 rounded-xl border p-8 text-center"
    >
      <Wallet class="size-8 text-muted-foreground" aria-hidden="true" />
      <p>No budgets yet.</p>
    </div>
    <ul v-else-if="loaded" ref="list" aria-label="Budgets" class="divide-y rounded-xl border">
      <li v-for="row in rows" :key="row.id" class="flex flex-col gap-2 p-3">
        <div class="flex items-start gap-3">
          <div class="flex min-w-0 flex-1 flex-col gap-0.5 break-words">
            <h2 class="flex items-center gap-1.5 font-medium">
              <GroupMark :group="row.groupId" />
              <span class="min-w-0 break-words">{{ row.name }}</span>
            </h2>
            <p class="text-sm text-muted-foreground">{{ row.under }}</p>
            <p class="text-sm text-muted-foreground">{{ row.details }}</p>
          </div>
          <div class="flex shrink-0 flex-col items-end gap-1">
            <Money v-if="row.target !== null" :minor="row.target" />
            <div class="flex gap-2">
              <button
                type="button"
                class="rounded-md border px-3 py-1 text-sm"
                :aria-label="`Change ${row.name}, ${row.under}`"
                @click="open({ kind: 'budget', id: row.id })"
              >
                Change
              </button>
              <button
                type="button"
                class="rounded-md border px-3 py-1 text-sm text-destructive"
                :data-remove="row.id"
                :aria-label="`Remove ${row.name}, ${row.under}`"
                @click="ask(row.id)"
              >
                Remove
              </button>
            </div>
          </div>
        </div>
        <div
          v-if="asking === row.id"
          role="alertdialog"
          tabindex="-1"
          :aria-labelledby="`remove-budget-${String(row.id)}`"
          class="flex flex-col gap-2 rounded-md border border-destructive p-3 text-sm"
        >
          <p :id="`remove-budget-${String(row.id)}`" class="break-words">
            Remove the {{ row.name }} budget? It stays for past months and the window under way.
          </p>
          <p v-if="edits.remove.isError.value" role="alert" class="text-destructive">
            {{ edits.remove.error.value?.message }}
          </p>
          <div class="flex flex-wrap gap-2">
            <button
              type="button"
              class="rounded-md border px-3 py-1 text-destructive"
              :disabled="edits.remove.isPending.value"
              @click="remove(row.id, row.name)"
            >
              Remove
            </button>
            <button type="button" class="rounded-md border px-3 py-1" @click="cancel(row.id)">
              Cancel
            </button>
          </div>
        </div>
      </li>
    </ul>

    <BudgetSheet :open-for="openFor" @close="openFor = undefined" @saved="saved" />
  </div>
</template>
