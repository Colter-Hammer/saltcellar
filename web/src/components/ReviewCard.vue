<script setup lang="ts">
// Review's big card (docs/spec/m3-categorization-review.md#review): one waiting transaction, why
// it's here, its suggestions as large buttons with their confidence, and Other category for the
// rest. It only says what was picked; the screen saves it.
import { computed, onBeforeUnmount, ref } from 'vue'
import type { ReviewItem } from '@/api/review'
import CategorySheet from '@/components/CategorySheet.vue'
import GroupMark from '@/components/GroupMark.vue'
import Money from '@/components/Money.vue'
import { formatDate, useFormatting } from '@/lib/format'
import { payeeLabel } from '@/lib/transactions'

const props = defineProps<{
  item: ReviewItem
  /** A pick is being saved: the buttons wait, but keep the focus. */
  saving: boolean
  /** Why the last pick for this one wasn't saved. */
  failure?: string | undefined
}>()
const emit = defineEmits<{ pick: [categoryId: number] }>()

const formatting = useFormatting()

// The next card's suggestions land where the last one's were, so for a moment they ignore presses: the
// second half of a double press mustn't categorize a transaction nobody has read *(agent)*.
const SETTLE_MS = 400
const settling = ref(true)
const timer = globalThis.setTimeout(() => (settling.value = false), SETTLE_MS)
onBeforeUnmount(() => {
  globalThis.clearTimeout(timer)
})
const waits = computed(() => props.saving || settling.value)

function pickSuggestion(categoryId: number) {
  if (!waits.value) emit('pick', categoryId)
}
</script>

<template>
  <article
    aria-labelledby="review-payee"
    class="flex flex-col gap-5 rounded-2xl border bg-card p-5 shadow-(--shadow-card) lg:p-6"
  >
    <header class="flex flex-col gap-1">
      <div class="flex items-start justify-between gap-3">
        <h2
          id="review-payee"
          tabindex="-1"
          class="min-w-0 text-xl font-semibold break-words outline-none"
        >
          {{ payeeLabel(item.transaction) }}
        </h2>
        <Money class="text-xl" :minor="item.transaction.amount_minor" signed />
      </div>
      <p
        v-if="item.transaction.payee !== null"
        class="text-sm break-words text-muted-foreground"
        data-testid="review-raw"
      >
        {{ item.transaction.raw_description }}
      </p>
      <p class="text-sm text-muted-foreground">
        {{ formatDate(item.transaction.date, formatting) }} · {{ item.transaction.account }}
        <template v-if="item.transaction.status === 'pending'">· Pending</template>
      </p>
      <p v-if="item.reason" class="mt-2 text-sm">
        <span class="text-muted-foreground">Why it’s here:</span> {{ item.reason }}
      </p>
    </header>

    <div role="group" aria-label="Pick a category" class="flex flex-col gap-2">
      <button
        v-for="suggestion in item.suggestions"
        :key="suggestion.category_id"
        type="button"
        class="flex min-h-14 items-center gap-2 rounded-xl border px-4 py-3 text-left text-base font-medium hover:bg-accent"
        :class="{ 'opacity-50': saving }"
        :aria-disabled="waits"
        @click="pickSuggestion(suggestion.category_id)"
      >
        <GroupMark :category="suggestion.category_id" />
        <span class="min-w-0 flex-1 break-words">{{ suggestion.category }}</span>
        <span class="text-sm font-normal text-muted-foreground tabular-nums"
          >{{ suggestion.confidence }}%<span class="sr-only"> confidence</span></span
        >
      </button>
      <CategorySheet
        :about="payeeLabel(item.transaction)"
        :disabled="saving"
        @pick="emit('pick', $event)"
      >
        <button
          type="button"
          class="min-h-14 rounded-xl border border-dashed px-4 py-3 text-base hover:bg-accent"
          :class="{ 'opacity-50': saving }"
          :aria-disabled="saving"
        >
          Other category
        </button>
      </CategorySheet>
    </div>

    <p v-if="failure" role="alert" class="text-destructive">{{ failure }}</p>

    <RouterLink
      :to="`/transactions/${String(item.transaction.id)}`"
      class="inline-flex items-center self-start text-sm text-muted-foreground underline"
    >
      Open the transaction
    </RouterLink>
  </article>
</template>
