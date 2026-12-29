<script setup lang="ts">
// The budget setup form in a sheet on a phone and a dialog on a desktop
// (docs/spec/m4-budgets-reports.md#budget-setup), for Settings › Budgets and the Budget screen. It's
// open while `openFor` is set. A group or category with an active budget opens it for changing,
// else for adding one *(agent)*. It saves, says so to its opener with the server's cap warning,
// and closes.
import {
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogOverlay,
  DialogPortal,
  DialogRoot,
  DialogTitle,
} from 'reka-ui'
import { computed, ref, watch } from 'vue'
import {
  type BudgetChange,
  type NewBudget,
  type SavedBudget,
  useBudgetEdits,
  useBudgets,
} from '@/api/budgets'
import { useCategories } from '@/api/categories'
import { ApiError } from '@/api/client'
import { useHousehold } from '@/api/household'
import BudgetForm from '@/components/BudgetForm.vue'
import type { BudgetErrors, BudgetFor } from '@/lib/budgets'
import { useFormatting } from '@/lib/format'
import { todayIn } from '@/lib/manual'

const props = defineProps<{
  openFor?: BudgetFor | undefined
  /** The month on screen, `YYYY-MM`; left out, the current one. */
  month?: string | undefined
}>()
const emit = defineEmits<{
  close: []
  saved: [saved: SavedBudget]
  /** Focus is about to go back to whatever opened the sheet; prevent it to put it elsewhere. */
  returnFocus: [event: Event]
}>()

const budgets = useBudgets()
const categories = useCategories()
const household = useHousehold()
const formatting = useFormatting()
const edits = useBudgetEdits()

const month = computed(() => {
  const zone = household.data.value?.timezone
  return props.month ?? (zone === undefined ? undefined : todayIn(zone).slice(0, 7))
})
const loadFailure = computed(
  () => (budgets.error.value ?? categories.error.value ?? household.error.value)?.message,
)

const failure = ref('')
const refused = ref<BudgetErrors>()
function clear() {
  failure.value = ''
  refused.value = undefined
}
/** Counts the openings, so a save that lands late leaves a later one's form alone. */
const opening = ref(0)
watch(
  () => props.openFor,
  () => {
    opening.value += 1
    clear()
  },
)

async function save(request: () => Promise<SavedBudget>) {
  const mine = opening.value
  let saved: SavedBudget
  try {
    saved = await request()
  } catch (error) {
    if (mine !== opening.value) return
    refused.value = error instanceof ApiError ? error.fields : undefined
    failure.value = error instanceof Error ? error.message : String(error)
    return
  }
  emit('saved', saved)
  if (mine === opening.value) emit('close')
}
const add = (budget: NewBudget) => save(() => edits.add.mutateAsync(budget))
const change = (id: number, body: BudgetChange) =>
  save(() => edits.change.mutateAsync({ id, body }))

function onOpen(open: boolean) {
  if (!open) emit('close')
}
</script>

<template>
  <DialogRoot :open="openFor !== undefined" @update:open="onOpen">
    <DialogPortal>
      <DialogOverlay class="fixed inset-0 z-50 bg-black/40" />
      <DialogContent
        class="fixed inset-x-0 bottom-0 z-50 flex max-h-[85dvh] flex-col gap-3 overflow-y-auto rounded-t-2xl border bg-background p-4 pb-[max(1rem,env(safe-area-inset-bottom))] lg:inset-auto lg:top-1/2 lg:left-1/2 lg:w-full lg:max-w-2xl lg:-translate-x-1/2 lg:-translate-y-1/2 lg:rounded-2xl"
        @close-auto-focus="emit('returnFocus', $event)"
      >
        <div class="flex items-center justify-between gap-2">
          <DialogTitle class="font-semibold">Budget</DialogTitle>
          <DialogClose class="rounded-md px-2 py-1 text-sm hover:bg-accent">Close</DialogClose>
        </div>
        <DialogDescription class="sr-only">
          A spending target for a group or a category.
        </DialogDescription>
        <BudgetForm
          v-if="openFor && month && budgets.data.value && categories.data.value"
          :key="opening"
          :open-for="openFor"
          :groups="categories.data.value.groups"
          :budgets="budgets.data.value.budgets"
          :month="month"
          :formatting="formatting"
          :saving="edits.add.isPending.value || edits.change.isPending.value"
          :failure="failure"
          :refused="refused"
          @submit="clear"
          @add="add"
          @change="change"
          @cancel="emit('close')"
        />
        <p v-else-if="loadFailure" role="alert" class="text-destructive">{{ loadFailure }}</p>
        <p v-else role="status" class="text-muted-foreground">Loading…</p>
      </DialogContent>
    </DialogPortal>
  </DialogRoot>
</template>
