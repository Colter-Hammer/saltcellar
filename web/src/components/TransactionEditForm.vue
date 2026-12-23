<script setup lang="ts">
// What a person can change on any transaction, saved together
// (docs/spec/m3-categorization-review.md#transactions-editing-arrives): so far its category. A
// split row or a transfer leg has none to set, so it shows nothing for them *(agent)*. Give it the
// transaction's id as its key, so another row starts afresh.
import { computed, ref, watch } from 'vue'
import { ApiError } from '@/api/client'
import { type Transaction, useSetCategory } from '@/api/transactions'
import CategoryPicker from '@/components/CategoryPicker.vue'

const props = defineProps<{ transaction: Transaction }>()

const setCategory = useSetCategory()
const current = computed(() => String(props.transaction.category_id ?? ''))
const category = ref('')
watch(current, (value) => (category.value = value), { immediate: true })
const editable = computed(
  () => !props.transaction.split && props.transaction.transfer_account_id === null,
)
const changed = computed(() => category.value !== '' && category.value !== current.value)
const failure = ref('')

async function save() {
  failure.value = ''
  try {
    await setCategory.mutateAsync({
      id: props.transaction.id,
      categoryId: Number(category.value),
    })
  } catch (error) {
    failure.value = error instanceof ApiError ? error.message : 'Something went wrong.'
  }
}
</script>

<template>
  <form
    v-if="editable"
    aria-label="Changes"
    class="flex flex-col items-start gap-2"
    @submit.prevent="save"
  >
    <div class="flex w-full flex-col gap-1">
      <span class="text-muted-foreground" aria-hidden="true">Category</span>
      <CategoryPicker v-model="category" label="Category" placeholder="Choose a category…" />
    </div>
    <button
      type="submit"
      class="rounded-md bg-primary px-3 py-1 text-primary-foreground disabled:opacity-50"
      :disabled="!changed || setCategory.isPending.value"
    >
      Save
    </button>
    <p v-if="failure" role="alert" class="text-destructive">{{ failure }}</p>
  </form>
</template>
