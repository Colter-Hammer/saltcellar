<script setup lang="ts">
// What a person can change on any transaction, saved together
// (docs/spec/m3-categorization-review.md#transactions-editing-arrives): category, payee, memo,
// tags and exclude from budget. Only what was changed is sent. A split row or a transfer leg has
// no category to set *(agent)*; a split's lines, or splitting a row, are in the split sheet, saved on
// their own. A typed payee is this row's alone: no payee is renamed. Give it the
// transaction's id as its key, so another row starts afresh.
import { computed, ref, watch } from 'vue'
import { ApiError } from '@/api/client'
import {
  type Transaction,
  type TransactionChange,
  useEditTransaction,
  usePayees,
  useSetCategory,
} from '@/api/transactions'
import CategoryPicker from '@/components/CategoryPicker.vue'
import FormField from '@/components/FormField.vue'
import SplitSheet from '@/components/SplitSheet.vue'
import { splitTags } from '@/lib/manual'
import { categoryLabel } from '@/lib/transactions'

const props = defineProps<{ transaction: Transaction }>()

const setCategory = useSetCategory()
const edit = useEditTransaction()
const payees = usePayees()

/** A row's values, as the fields show them. */
function fieldsOf(row: Transaction) {
  return {
    category: String(row.category_id ?? ''),
    payee: row.payee ?? '',
    memo: row.memo ?? '',
    tags: row.tags.join(' '),
    excluded: row.excluded,
  }
}
const current = computed(() => fieldsOf(props.transaction))
const fields = ref({ ...current.value })
// A field follows the row when the row's value changes, keeping what's typed in the others.
for (const key of ['category', 'payee', 'memo', 'tags', 'excluded'] as const) {
  watch(
    () => current.value[key],
    (value) => Object.assign(fields.value, { [key]: value }),
  )
}

/**
 * After a save, shows what the row has, even where the server kept a value as it was, which the
 * watchers above never see. A field typed in since `sent` keeps what's typed.
 */
function reset(sent: typeof fields.value, saved: typeof fields.value) {
  for (const key of ['category', 'payee', 'memo', 'tags', 'excluded'] as const) {
    if (fields.value[key] === sent[key]) Object.assign(fields.value, { [key]: saved[key] })
  }
}

const editable = computed(
  () => !props.transaction.split && props.transaction.transfer_account_id === null,
)
const categoryChanged = computed(
  () =>
    editable.value &&
    fields.value.category !== '' &&
    fields.value.category !== current.value.category,
)
const change = computed<TransactionChange>(() => {
  const { payee, memo, tags, excluded } = fields.value
  const names = splitTags(tags).map((tag) => tag.replace(/^#/, ''))
  const same = [...new Set(names)].sort().join(' ') === [...props.transaction.tags].sort().join(' ')
  return {
    ...(payee.trim() !== current.value.payee.trim() && { payee: payee.trim() }),
    ...(memo.trim() !== current.value.memo.trim() && { memo: memo.trim() }),
    ...(!same && { tags: names }),
    ...(excluded !== current.value.excluded && { excluded }),
  }
})
const changed = computed(() => categoryChanged.value || Object.keys(change.value).length > 0)

const failure = ref('')
const errors = ref<Readonly<Record<string, string>>>({})
const saving = computed(() => setCategory.isPending.value || edit.isPending.value)

async function save() {
  failure.value = ''
  errors.value = {}
  const { id } = props.transaction
  // The details go first: they're what can be refused for how they're typed.
  const category = categoryChanged.value ? Number(fields.value.category) : undefined
  const sent = { ...fields.value }
  try {
    let saved: Transaction | undefined
    if (Object.keys(change.value).length > 0) {
      saved = await edit.mutateAsync({ id, change: change.value })
    }
    if (category !== undefined) {
      saved = await setCategory.mutateAsync({ id, categoryId: category })
    }
    if (saved) reset(sent, fieldsOf(saved))
  } catch (error) {
    if (error instanceof ApiError && error.code === 'validation_failed') errors.value = error.fields
    failure.value = error instanceof ApiError ? error.message : 'Something went wrong.'
  }
}
</script>

<template>
  <form aria-label="Changes" class="flex flex-col items-start gap-2" @submit.prevent="save">
    <div v-if="editable" class="flex w-full flex-col gap-1">
      <span class="text-muted-foreground" aria-hidden="true">Category</span>
      <div class="flex items-center gap-2">
        <CategoryPicker
          v-model="fields.category"
          label="Category"
          placeholder="Choose a category…"
        />
        <SplitSheet :transaction="transaction">
          <button type="button" class="rounded-md border px-3 py-1">Split</button>
        </SplitSheet>
      </div>
    </div>
    <div v-else-if="transaction.split" class="flex w-full flex-col gap-1">
      <span class="text-muted-foreground">Category</span>
      <div class="flex items-center gap-2">
        <span>{{ categoryLabel(transaction) }}</span>
        <SplitSheet :transaction="transaction">
          <button type="button" class="rounded-md border px-3 py-1">Edit split</button>
        </SplitSheet>
      </div>
    </div>
    <div class="flex w-full flex-col gap-2">
      <FormField
        v-model="fields.payee"
        name="change-payee"
        label="Payee"
        list="change-payees"
        autocomplete="off"
        hint="Changes this transaction only."
        :error="errors.payee"
      />
      <datalist id="change-payees">
        <option v-for="payee in payees.data.value ?? []" :key="payee.id" :value="payee.name" />
      </datalist>
      <FormField v-model="fields.memo" name="change-memo" label="Memo" :error="errors.memo" />
      <FormField
        v-model="fields.tags"
        name="change-tags"
        label="Tags"
        hint="Separate them with spaces or commas."
        autocomplete="off"
        :error="errors.tags"
      />
    </div>
    <label class="inline-flex min-h-11 items-center gap-2 lg:min-h-0">
      <input v-model="fields.excluded" type="checkbox" class="size-4" />
      Exclude from budgets
    </label>
    <button
      type="submit"
      class="rounded-md bg-primary px-3 py-1 text-primary-foreground disabled:opacity-50"
      :disabled="!changed || saving"
    >
      Save
    </button>
    <p v-if="failure" role="alert" class="text-destructive">{{ failure }}</p>
  </form>
</template>
