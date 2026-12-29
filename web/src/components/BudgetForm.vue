<script setup lang="ts">
// The budget setup form (docs/spec/m4-budgets-reports.md#budget-setup). New: what it's for, the
// amount, the period, the first window's start month, and repeating or one-time. Changing one:
// only the amount, for one window, From now on or This window only; the rest is shown as it is,
// since only the amount can change. Beside it, the group's cap against its category limits as
// they'd be after saving, with a warning that never blocks the save *(agent)*.
import { TriangleAlert } from '@lucide/vue'
import { computed, nextTick, ref, useTemplateRef, watch } from 'vue'
import type { Budget, BudgetChange, BudgetScope, NewBudget } from '@/api/budgets'
import type { CategoryGroup } from '@/api/categories'
import FormField from '@/components/FormField.vue'
import Money from '@/components/Money.vue'
import {
  addMonths,
  type BudgetErrors,
  type BudgetFields,
  type BudgetFor,
  budgetFor,
  capAt,
  firstWindows,
  formatMonth,
  formatWindow,
  openingWindow,
  periodOf,
  periodText,
  readChange,
  readNew,
  readSubject,
  subjectOf,
  subjectValue,
  targetAt,
  windowChoices,
} from '@/lib/budgets'
import { type Formatting, parseMoney } from '@/lib/format'
import { amountText } from '@/lib/manual'

const props = defineProps<{
  /** What the form was opened for. */
  openFor: BudgetFor
  groups: CategoryGroup[]
  budgets: Budget[]
  /** The month the form was opened from, `YYYY-MM`. */
  month: string
  formatting: Formatting
  saving?: boolean
  /** Why the last save didn't happen, and the server's word on each field. */
  failure?: string | undefined
  refused?: BudgetErrors | undefined
}>()
const emit = defineEmits<{
  /** Save was pressed, whether or not there's anything to send. */
  submit: []
  add: [budget: NewBudget]
  change: [id: number, change: BudgetChange]
  cancel: []
}>()

// Settled when the form opens, so a reload under it can't turn one mode into the other.
const openFor = props.openFor
const editedId =
  openFor.kind === 'budget'
    ? openFor.id
    : openFor.kind === 'new'
      ? undefined
      : budgetFor(props.budgets, openFor, props.month)?.id
const edited = computed(() => props.budgets.find((b) => b.id === editedId))

const fields = ref<BudgetFields>({
  subject: openFor.kind === 'group' || openFor.kind === 'category' ? subjectValue(openFor) : '',
  amount: '',
  period: 'monthly',
  months: '3',
  startMonth: props.month,
  repeats: true,
})

const windowStart = ref(
  edited.value === undefined ? '' : openingWindow(edited.value, props.month).first,
)
const scope = ref<BudgetScope | ''>('')
const oneTime = computed(() => edited.value !== undefined && !edited.value.repeats)

/** The window's target as typed, until something else is. */
const amountOf = (start: string) => {
  const target = edited.value && targetAt(edited.value, start)
  return target == null ? '' : amountText(target, props.formatting)
}
if (edited.value) fields.value.amount = amountOf(windowStart.value)
watch(windowStart, (start, before) => {
  if (fields.value.amount === amountOf(before)) fields.value.amount = amountOf(start)
})

const typed = ref<BudgetErrors>({})
const errors = computed<BudgetErrors>(() => ({ ...props.refused, ...typed.value }))
watch(
  () => props.refused,
  (refused) => {
    // Cleared as a save starts, which says nothing about what's typed.
    if (!refused) return
    typed.value = {}
    void focusInvalid()
  },
)

const form = useTemplateRef<HTMLFormElement>('form')
/** Takes the reader, and the screen, to the first field that's wrong. */
async function focusInvalid() {
  await nextTick()
  form.value?.querySelector<HTMLElement>('[aria-invalid="true"]')?.focus()
}

// Hidden groups and categories aren't offered, unless the form was opened for one.
const offered = computed(() =>
  props.groups
    .filter((group) => group.kind === 'expense')
    .map((group) => ({
      ...group,
      categories: group.categories.filter(
        (c) => !c.hidden || fields.value.subject === `category:${String(c.id)}`,
      ),
    }))
    .filter(
      (group) =>
        !group.hidden ||
        fields.value.subject === `group:${String(group.id)}` ||
        group.categories.some((c) => fields.value.subject === `category:${String(c.id)}`),
    ),
)

const subject = computed(() =>
  edited.value ? subjectOf(edited.value) : readSubject(fields.value.subject),
)
const group = computed(() => {
  const chosen = subject.value
  if (chosen === null) return undefined
  return props.groups.find((g) =>
    chosen.kind === 'group' ? g.id === chosen.id : g.categories.some((c) => c.id === chosen.id),
  )
})
const categoryName = (id: number) =>
  props.groups.flatMap((g) => g.categories).find((c) => c.id === id)?.name ?? 'A category'
const subjectName = computed(() => {
  if (subject.value === null) return ''
  return subject.value.kind === 'group'
    ? `${group.value?.name ?? ''} (whole group)`
    : categoryName(subject.value.id)
})

const locale = computed(() => props.formatting.locale)
/** Two years back to three ahead *(agent)*. */
const startMonths = computed(() =>
  Array.from({ length: 61 }, (_, i) => addMonths(props.month, i - 24)),
)
const period = computed(() => edited.value?.period_months ?? periodOf(fields.value))
const preview = computed(() => {
  const months = periodOf(fields.value)
  if (months === null) return []
  return firstWindows({
    start_month: fields.value.startMonth,
    period_months: months,
    repeats: fields.value.repeats,
  }).map((window) => formatWindow(window, locale.value))
})
const choices = computed(() => {
  if (!edited.value) return []
  const opened = openingWindow(edited.value, props.month).first
  return windowChoices(edited.value, props.month, opened).map((window) => ({
    value: window.first,
    label: formatWindow(window, locale.value),
  }))
})

/** The month the panel judges: the first of the window saved. */
const judged = computed(() => (edited.value ? windowStart.value : fields.value.startMonth))
const cap = computed(() => {
  const chosen = subject.value
  if (chosen === null || group.value === undefined) return undefined
  const minor = parseMoney(fields.value.amount, props.formatting)
  return capAt(props.budgets, group.value.id, judged.value, {
    subject: chosen,
    groupId: group.value.id,
    periodMonths: period.value ?? 1,
    target: period.value === null || minor === null || minor < 0 ? null : minor,
  })
})

function submit() {
  typed.value = {}
  emit('submit')
  if (edited.value) {
    const read = readChange(
      {
        amount: fields.value.amount,
        // A one-time budget has one window, so there's nothing to ask.
        scope: oneTime.value ? 'from_now_on' : scope.value,
        windowStart: windowStart.value,
      },
      props.formatting,
    )
    if ('errors' in read) refuse(read.errors)
    else emit('change', edited.value.id, read.change)
    return
  }
  const read = readNew(fields.value, props.formatting)
  if ('errors' in read) refuse(read.errors)
  else emit('add', read.budget)
}

function refuse(found: BudgetErrors) {
  typed.value = found
  void focusInvalid()
}

const select = 'w-full rounded-md border bg-background px-3 py-2'
const choice = 'flex min-h-row-touch items-center gap-2 text-sm lg:min-h-8'
</script>

<template>
  <p v-if="editedId !== undefined && !edited" role="alert" class="text-destructive">
    There's no such budget.
  </p>
  <p v-else-if="edited && edited.archived_month != null" role="alert" class="text-destructive">
    This budget was removed. Add a new one instead.
  </p>
  <form
    v-else
    ref="form"
    :aria-label="edited ? 'Change budget' : 'New budget'"
    class="grid gap-4 lg:grid-cols-[minmax(0,1fr)_minmax(0,15rem)]"
    novalidate
    @submit.prevent="submit"
  >
    <div class="flex min-w-0 flex-col gap-4">
      <dl v-if="edited" class="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-sm">
        <dt class="text-muted-foreground">For</dt>
        <dd class="break-words">{{ subjectName }}</dd>
        <dt class="text-muted-foreground">Period</dt>
        <dd>{{ periodText(edited) }}</dd>
        <dt class="text-muted-foreground">Starts</dt>
        <dd>{{ formatMonth(edited.start_month, locale) }}</dd>
      </dl>
      <div v-else class="flex flex-col gap-1.5">
        <label for="budget-subject" class="text-sm font-medium">For</label>
        <select
          id="budget-subject"
          v-model="fields.subject"
          :class="select"
          :aria-invalid="errors.category_id || errors.group_id ? true : undefined"
          :aria-describedby="
            errors.category_id || errors.group_id ? 'budget-subject-error' : undefined
          "
        >
          <option value="" disabled>Choose a group or category…</option>
          <optgroup v-for="g in offered" :key="g.id" :label="g.name">
            <option :value="`group:${g.id}`">{{ g.name }} (whole group)</option>
            <option v-for="c in g.categories" :key="c.id" :value="`category:${c.id}`">
              {{ c.name }}
            </option>
          </optgroup>
        </select>
        <p
          v-if="errors.category_id || errors.group_id"
          id="budget-subject-error"
          class="text-sm text-destructive"
        >
          {{ errors.category_id || errors.group_id }}
        </p>
      </div>

      <div v-if="edited && !oneTime" class="flex flex-col gap-1.5">
        <label for="budget-window" class="text-sm font-medium">Window</label>
        <select
          id="budget-window"
          v-model="windowStart"
          :class="select"
          :aria-invalid="errors.window_start ? true : undefined"
          :aria-describedby="errors.window_start ? 'budget-window-error' : undefined"
        >
          <option v-for="w in choices" :key="w.value" :value="w.value">{{ w.label }}</option>
        </select>
        <p v-if="errors.window_start" id="budget-window-error" class="text-sm text-destructive">
          {{ errors.window_start }}
        </p>
      </div>

      <FormField
        v-model="fields.amount"
        name="budget-amount"
        label="Amount"
        inputmode="decimal"
        autocomplete="off"
        :hint="
          (period ?? 1) > 1 ? `For the whole ${String(period)} months, not each month.` : undefined
        "
        :error="errors.target_minor"
      />

      <template v-if="!edited">
        <fieldset class="flex flex-col gap-1">
          <legend class="mb-1 text-sm font-medium">Period</legend>
          <div class="flex flex-wrap gap-x-4">
            <label :class="choice">
              <input v-model="fields.period" type="radio" name="budget-period" value="monthly" />
              Monthly
            </label>
            <label :class="choice">
              <input v-model="fields.period" type="radio" name="budget-period" value="months" />
              Every N months
            </label>
          </div>
          <FormField
            v-if="fields.period === 'months'"
            v-model="fields.months"
            name="budget-months"
            label="Months in each window"
            inputmode="numeric"
            autocomplete="off"
            :error="errors.period_months"
          />
        </fieldset>

        <div class="flex flex-col gap-1.5">
          <label for="budget-start" class="text-sm font-medium">First window starts</label>
          <select
            id="budget-start"
            v-model="fields.startMonth"
            :class="select"
            :aria-invalid="errors.start_month ? true : undefined"
            :aria-describedby="errors.start_month ? 'budget-start-error' : undefined"
          >
            <option v-for="m in startMonths" :key="m" :value="m">
              {{ formatMonth(m, locale) }}
            </option>
          </select>
          <p v-if="errors.start_month" id="budget-start-error" class="text-sm text-destructive">
            {{ errors.start_month }}
          </p>
        </div>

        <fieldset class="flex flex-col gap-1">
          <legend class="mb-1 text-sm font-medium">Repeats</legend>
          <div class="flex flex-wrap gap-x-4">
            <label :class="choice">
              <input v-model="fields.repeats" type="radio" name="budget-repeats" :value="true" />
              Repeating
            </label>
            <label :class="choice">
              <input v-model="fields.repeats" type="radio" name="budget-repeats" :value="false" />
              One time
            </label>
          </div>
        </fieldset>

        <p v-if="preview.length > 0" class="text-sm text-muted-foreground" data-testid="windows">
          <template v-if="fields.repeats"> Windows: {{ preview.join(', ') }}, and so on. </template>
          <template v-else>Only {{ preview[0] }}.</template>
        </p>
      </template>

      <fieldset
        v-else-if="!oneTime"
        class="flex flex-col gap-1"
        :aria-describedby="errors.applies_to ? 'budget-scope-error' : undefined"
      >
        <legend class="mb-1 text-sm font-medium">Change it</legend>
        <label :class="choice">
          <input
            v-model="scope"
            type="radio"
            name="budget-scope"
            value="from_now_on"
            :aria-invalid="errors.applies_to ? true : undefined"
          />
          From now on
        </label>
        <label :class="choice">
          <input v-model="scope" type="radio" name="budget-scope" value="this_window" />
          This window only
        </label>
        <p v-if="scope === 'from_now_on'" class="text-sm text-muted-foreground">
          Replaces amounts set to start later. Single windows changed after this one keep theirs.
        </p>
        <p
          v-if="errors.applies_to"
          id="budget-scope-error"
          role="alert"
          class="text-sm text-destructive"
        >
          {{ errors.applies_to }}
        </p>
      </fieldset>
    </div>

    <aside
      v-if="cap && group"
      aria-labelledby="budget-cap-heading"
      class="flex min-w-0 flex-col gap-2 self-start rounded-xl border p-3 text-sm"
    >
      <h3 id="budget-cap-heading" class="font-medium break-words">
        {{ group.name }} in {{ formatMonth(judged, locale) }}
      </h3>
      <p class="flex justify-between gap-2">
        <span>Group cap</span>
        <Money v-if="cap.cap !== null" :minor="cap.cap" />
        <span v-else class="text-muted-foreground">No monthly cap</span>
      </p>
      <ul v-if="cap.limits.length > 0" aria-label="Category limits" class="flex flex-col gap-1">
        <li v-for="limit in cap.limits" :key="limit.categoryId" class="flex justify-between gap-2">
          <span class="min-w-0 break-words text-muted-foreground">
            {{ categoryName(limit.categoryId) }}
          </span>
          <Money :minor="limit.target" />
        </li>
      </ul>
      <p class="flex justify-between gap-2 border-t pt-2">
        <span>Category limits</span>
        <Money :minor="cap.total" />
      </p>
      <p v-if="(period ?? 1) > 1" class="text-muted-foreground">
        Budgets over several months don't count toward a monthly cap.
      </p>
      <p role="status" :class="{ 'sr-only': !cap.over }">
        <span v-if="cap.over" class="flex items-start gap-2 text-near-limit">
          <TriangleAlert class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
          The category limits add up to more than the group's cap. You can still save.
        </span>
      </p>
    </aside>

    <div class="flex flex-col gap-2 lg:col-span-2">
      <p v-if="failure" role="alert" class="text-sm text-destructive">{{ failure }}</p>
      <div class="flex gap-2">
        <button
          type="submit"
          class="rounded-md bg-primary px-3 py-2 text-primary-foreground disabled:opacity-50"
          :disabled="saving"
        >
          Save
        </button>
        <button type="button" class="rounded-md border px-3 py-2" @click="emit('cancel')">
          Cancel
        </button>
      </div>
    </div>
  </form>
</template>
