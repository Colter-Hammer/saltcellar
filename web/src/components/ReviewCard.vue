<script setup lang="ts">
// Review's big card (docs/spec/m3-categorization-review.md#review): one waiting transaction, why
// it's here, its suggestions as large buttons with their confidence, and Other category for the
// rest. Below them Split, Transfer and Skip, and the payee's Always review; a look-alike payee is offered for
// merging, which asks first. It only says what was chosen; the screen does it.
import { computed, nextTick, onBeforeUnmount, ref, useTemplateRef } from 'vue'
import type { Payee } from '@/api/payees'
import type { ReviewItem } from '@/api/review'
import type { SplitLineEntry } from '@/api/transactions'
import AccountSheet from '@/components/AccountSheet.vue'
import CategorySheet from '@/components/CategorySheet.vue'
import MergeConfirm from '@/components/MergeConfirm.vue'
import GroupMark from '@/components/GroupMark.vue'
import Money from '@/components/Money.vue'
import SplitSheet from '@/components/SplitSheet.vue'
import { formatDate, useFormatting } from '@/lib/format'
import { payeeLabel } from '@/lib/transactions'

const props = defineProps<{
  item: ReviewItem
  /** Its payee, once the payees have loaded. */
  payee: Payee | undefined
  /** The payee it looks like, to merge into. */
  lookAlike: Payee | undefined
  /** Something is being saved: the buttons wait, but keep the focus. */
  saving: boolean
  /** There's another to skip to. */
  canSkip: boolean
  /** Saves a split; throws when it wasn't. */
  split: (lines: SplitLineEntry[]) => Promise<void>
  /** Why the last change to this one wasn't saved. */
  failure?: string | undefined
}>()
const emit = defineEmits<{
  pick: [categoryId: number]
  transfer: [accountId: number]
  skip: []
  alwaysReview: [on: boolean]
  merge: []
}>()

const formatting = useFormatting()

// The next card's suggestions and Skip land where the last one's were, so for a moment they ignore
// presses: the second half of a double press mustn't decide or skip a transaction nobody has read
// *(agent)*.
const SETTLE_MS = 400
const settling = ref(true)
const timer = globalThis.setTimeout(() => (settling.value = false), SETTLE_MS)
onBeforeUnmount(() => {
  globalThis.clearTimeout(timer)
})
const waits = computed(() => props.saving || settling.value)

// Opening the merge's confirmation moves the focus there; cancelling moves it back.
const confirming = ref(false)
const confirmation = useTemplateRef<{ show: () => void }>('confirmation')
const opener = useTemplateRef<HTMLButtonElement>('opener')
async function confirm(open: boolean) {
  confirming.value = open
  await nextTick()
  if (open) confirmation.value?.show()
  else opener.value?.focus()
}

/** The box shows the payee's setting, not the press, until that has changed. */
function tick(event: Event) {
  const box = event.target as HTMLInputElement
  const wanted = box.checked
  box.checked = !wanted
  if (!props.saving) emit('alwaysReview', wanted)
}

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

    <template v-if="payee && lookAlike">
      <MergeConfirm
        v-if="confirming"
        ref="confirmation"
        :from="payee"
        :into="lookAlike"
        :busy="saving"
        @merge="emit('merge')"
        @cancel="confirm(false)"
      />
      <p v-else class="flex flex-wrap items-center gap-2 text-sm">
        Same as {{ lookAlike.name }}?
        <button
          ref="opener"
          type="button"
          class="min-h-row-touch rounded-md border px-3 py-1 font-medium hover:bg-accent lg:min-h-0"
          :aria-label="`Merge ${payee.name} into ${lookAlike.name}`"
          @click="confirm(true)"
        >
          Merge
        </button>
      </p>
    </template>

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

    <div class="flex gap-2">
      <SplitSheet
        :transaction="{ ...item.transaction, splits: [] }"
        :save="split"
        :disabled="saving"
      >
        <button
          type="button"
          class="min-h-row-touch flex-1 rounded-md border px-3 py-2 hover:bg-accent"
          :class="{ 'opacity-50': saving }"
          :aria-disabled="saving"
        >
          Split
        </button>
      </SplitSheet>
      <AccountSheet
        :about="payeeLabel(item.transaction)"
        :minor="item.transaction.amount_minor"
        :own="item.transaction.account_id"
        :disabled="saving"
        @pick="emit('transfer', $event)"
      >
        <button
          type="button"
          class="min-h-row-touch flex-1 rounded-md border px-3 py-2 hover:bg-accent"
          :class="{ 'opacity-50': saving }"
          :aria-disabled="saving"
        >
          Transfer
        </button>
      </AccountSheet>
      <button
        type="button"
        class="min-h-row-touch flex-1 rounded-md border px-3 py-2 hover:bg-accent disabled:opacity-50"
        :class="{ 'opacity-50': saving }"
        :disabled="!canSkip"
        :aria-disabled="waits"
        @click="waits || emit('skip')"
      >
        Skip
      </button>
    </div>

    <label v-if="payee" class="flex min-h-row-touch items-center gap-2 lg:min-h-0">
      <input
        type="checkbox"
        class="size-4 shrink-0"
        :checked="payee.review_mode === 'always'"
        @change="tick"
      />
      <span class="min-w-0 break-words">Always review {{ payee.name }}</span>
    </label>

    <p v-if="failure" role="alert" class="text-destructive">{{ failure }}</p>

    <RouterLink
      :to="`/transactions/${String(item.transaction.id)}`"
      class="inline-flex items-center self-start text-sm text-muted-foreground underline"
    >
      Open the transaction
    </RouterLink>
  </article>
</template>
