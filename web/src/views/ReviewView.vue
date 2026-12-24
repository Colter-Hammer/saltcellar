<script setup lang="ts">
// The Review inbox (docs/spec/m3-categorization-review.md#review), one transaction at a time,
// oldest first: a pick, a split or a transfer is the person's own choice and brings up the next.
// Skip sends one to the back of the queue while this screen is open, and Undo takes back the last
// of these.
import { CircleCheck } from '@lucide/vue'
import { computed, nextTick, onBeforeUnmount, ref, watch } from 'vue'
import { ApiError } from '@/api/client'
import { type ReviewMode, usePayeeEdits, useSetReviewMode } from '@/api/payees'
import { type ReviewItem, useReviewCount, useReviewInbox, useUndoReview } from '@/api/review'
import { type SplitLineEntry, usePayees, useSetCategory, useSetSplits } from '@/api/transactions'
import { useMakeTransfer } from '@/api/transfers'
import ReviewCard from '@/components/ReviewCard.vue'
import { closestLookAlike } from '@/lib/payees'
import { reviewQueue, skipToBack } from '@/lib/review'
import { categoryLabel, payeeLabel } from '@/lib/transactions'

const inbox = useReviewInbox()
const count = useReviewCount()
const payees = usePayees()
const setCategory = useSetCategory()
const setSplits = useSetSplits()
const makeTransfer = useMakeTransfer()
const setReviewMode = useSetReviewMode()
const payeeEdits = usePayeeEdits()
const undoReview = useUndoReview()

/** Decided here, so not shown again even if the inbox couldn't be reloaded since. */
const decided = ref(new Set<number>())
const waiting = computed(() =>
  (inbox.data.value?.pages ?? [])
    .flatMap((page) => page.items)
    .filter(({ transaction }) => !decided.value.has(transaction.id)),
)

/** Skipped, the longest ago first. Kept nowhere else: leaving the screen forgets it *(agent)*. */
const skipped = ref<number[]>([])
const queue = computed(() => reviewQueue(waiting.value, skipped.value))

// Skipped ones come back only after every other, so the next page comes first. If that fails they
// come back all the same.
const wantsMore = computed(
  () =>
    queue.value.fresh.length === 0 && inbox.hasNextPage.value && !inbox.isFetchNextPageError.value,
)
// Once the screen is left the query's state stops changing, so the loop would never end.
let left = false
onBeforeUnmount(() => (left = true))
async function loadMore() {
  while (!left && wantsMore.value) await inbox.fetchNextPage({ cancelRefetch: false })
}
watch(wantsMore, () => void loadMore(), { immediate: true })

// The card stays put while its row waits: an older row arriving in a reload must not slide in
// under a finger about to pick *(agent)*.
const shownId = ref<number>()
const current = computed(
  () =>
    waiting.value.find(({ transaction }) => transaction.id === shownId.value) ??
    queue.value.fresh[0] ??
    (wantsMore.value ? undefined : queue.value.later[0]),
)
watch(
  () => current.value?.transaction.id,
  (id) => (shownId.value = id),
  { immediate: true },
)

/** There's another to skip to: loaded, or on a page that can still be. */
const canSkip = computed(
  () => waiting.value.length > 1 || (inbox.hasNextPage.value && !inbox.isFetchNextPageError.value),
)

const payee = computed(() => payees.data.value?.find(({ id }) => id === current.value?.payee_id))
const lookAlike = computed(() =>
  closestLookAlike(payee.value?.look_alikes ?? [], payees.data.value ?? []),
)

const saving = ref(false)
const failure = ref<{ id: number; message: string }>()
/** The last pick, split, transfer or skip, in words, and what Undo needs to take it back. */
const last = ref<{ id: number; message: string; skippedBefore?: number[] }>()
const undoFailure = ref('')
/** What a merge moved. */
const merged = ref('')
const screen = ref<HTMLElement>()

// While something saves, the count and the decided disagree for a moment, so the bar waits.
const progress = ref({ done: 0, total: 0 })
watch(
  [() => decided.value.size, count.data, saving],
  ([done, waits, busy]) => {
    if (!busy && waits !== undefined) progress.value = { done, total: done + waits }
  },
  { immediate: true },
)

function words(error: unknown): string {
  return error instanceof ApiError ? error.message : 'Something went wrong.'
}

/** Runs one change, the only one at a time; it throws what the change throws. */
async function change(run: () => Promise<void>) {
  saving.value = true
  failure.value = undefined
  undoFailure.value = ''
  merged.value = ''
  try {
    await run()
  } finally {
    saving.value = false
  }
}

/**
 * Focuses the card's payee, or the all-done line: the pressed button went with its card *(agent)*.
 */
async function focusNext() {
  await loadMore()
  await nextTick()
  screen.value?.querySelector<HTMLElement>('[tabindex="-1"]')?.focus()
}

/** `change` on card `id`, which says why it failed; the focus follows if the card went. */
async function changeCard(id: number, run: () => Promise<void>) {
  if (saving.value) return
  try {
    await change(run)
  } catch (error) {
    failure.value = { id, message: words(error) }
  }
  if (current.value?.transaction.id !== id) await focusNext()
}

function pick({ transaction }: ReviewItem, categoryId: number) {
  const { id } = transaction
  return changeCard(id, async () => {
    // Settles once the inbox has reloaded, so the next card's suggestions count this pick.
    const row = await setCategory.mutateAsync({ id, categoryId })
    decided.value.add(id)
    last.value = { id, message: `${payeeLabel(transaction)}: ${categoryLabel(row)}` }
  })
}

function transfer({ transaction }: ReviewItem, accountId: number) {
  const { id } = transaction
  return changeCard(id, async () => {
    const row = await makeTransfer.mutateAsync({ id, accountId })
    decided.value.add(id)
    last.value = { id, message: `${payeeLabel(transaction)}: ${categoryLabel(row)}` }
  })
}

/** The split sheet stays open and says why when this throws. */
async function split({ transaction }: ReviewItem, lines: SplitLineEntry[]) {
  const { id } = transaction
  try {
    await change(async () => {
      const row = await setSplits.mutateAsync({ id, lines })
      decided.value.add(id)
      last.value = { id, message: `${payeeLabel(transaction)}: ${categoryLabel(row)}` }
    })
  } finally {
    if (current.value?.transaction.id !== id) await focusNext()
  }
}

async function splitCurrent(lines: SplitLineEntry[]) {
  if (current.value) await split(current.value, lines)
}

function skip({ transaction }: ReviewItem) {
  const { id } = transaction
  failure.value = undefined
  undoFailure.value = ''
  merged.value = ''
  last.value = {
    id,
    message: `${payeeLabel(transaction)}: skipped`,
    skippedBefore: skipped.value,
  }
  skipped.value = skipToBack(skipped.value, id)
  shownId.value = undefined
  return focusNext()
}

/** Puts the last pick, split, transfer or skip back as it was, on the card again. */
async function undo() {
  const action = last.value
  if (saving.value || !action) return
  const { id, skippedBefore } = action
  try {
    await change(async () => {
      if (skippedBefore) skipped.value = skippedBefore
      else await undoReview.mutateAsync(id)
      decided.value.delete(id)
      last.value = undefined
      shownId.value = id
    })
  } catch (error) {
    undoFailure.value = words(error)
    // A refusal won't change; anything else can be tried again.
    if (error instanceof ApiError && (error.status === 404 || error.status === 409)) {
      last.value = undefined
      // It waits all the same when an earlier Undo worked but its answer was lost.
      if (inbox.data.value?.pages.some((page) => page.items.some((i) => i.transaction.id === id))) {
        decided.value.delete(id)
      }
    }
    return
  }
  await focusNext()
}

/** What each payee ticked here was set to before, for unticking it. */
const modeBefore = new Map<number, ReviewMode>()

function alwaysReview(id: number, on: boolean) {
  const target = payee.value
  if (!target) return
  return changeCard(id, async () => {
    const mode = on ? 'always' : (modeBefore.get(target.id) ?? 'auto')
    if (on) modeBefore.set(target.id, target.review_mode)
    await setReviewMode.mutateAsync({ id: target.id, mode })
  })
}

async function merge(id: number) {
  const [from, into] = [payee.value, lookAlike.value]
  if (!from || !into) return
  await changeCard(id, async () => {
    const { transactions } = await payeeEdits.merge(from.id, into.id)
    const moved = transactions === 1 ? '1 transaction' : `${String(transactions)} transactions`
    merged.value = `Merged ${from.name} into ${into.name}: ${moved} moved.`
  })
  // The card is another now, under the kept payee.
  if (merged.value !== '') await focusNext()
}
</script>

<template>
  <div ref="screen" class="mx-auto flex w-full max-w-lg flex-col gap-4 p-4 lg:py-10">
    <div v-if="progress.total > 0" class="flex flex-col gap-1">
      <div class="flex items-center gap-3 text-sm">
        <span class="shrink-0 tabular-nums" data-testid="review-progress"
          >{{ progress.done }} of {{ progress.total }} done</span
        >
        <span role="status" class="min-w-0 flex-1 truncate text-right text-muted-foreground">{{
          last?.message
        }}</span>
        <button
          type="button"
          class="min-h-row-touch shrink-0 rounded-md border px-3 py-1 font-medium hover:bg-accent disabled:opacity-50 lg:min-h-0"
          :aria-label="last ? `Undo ${last.message}` : 'Undo'"
          :aria-disabled="saving"
          :disabled="!last"
          @click="undo"
        >
          Undo
        </button>
      </div>
      <div
        role="progressbar"
        aria-label="Reviewed"
        aria-valuemin="0"
        :aria-valuemax="progress.total"
        :aria-valuenow="progress.done"
        class="h-1.5 overflow-hidden rounded-full bg-muted"
      >
        <div
          class="h-full rounded-full bg-primary transition-[width]"
          :style="{ width: `${String((progress.done / progress.total) * 100)}%` }"
        />
      </div>
    </div>
    <p v-if="undoFailure" role="alert" class="text-destructive">{{ undoFailure }}</p>
    <p v-if="merged" role="status" class="text-sm">{{ merged }}</p>
    <p v-if="inbox.isError.value" role="alert" class="text-destructive">
      {{ inbox.error.value?.message }}
    </p>
    <ReviewCard
      v-if="current"
      :key="`${String(current.transaction.id)}-${String(current.payee_id)}`"
      :item="current"
      :payee="payee"
      :look-alike="lookAlike"
      :saving="saving"
      :can-skip="canSkip"
      :split="splitCurrent"
      :failure="failure?.id === current.transaction.id ? failure.message : undefined"
      @pick="pick(current, $event)"
      @transfer="transfer(current, $event)"
      @skip="skip(current)"
      @always-review="alwaysReview(current.transaction.id, $event)"
      @merge="merge(current.transaction.id)"
    />
    <div
      v-else-if="inbox.isSuccess.value && !wantsMore"
      class="flex flex-col items-center gap-2 py-16 text-muted-foreground"
    >
      <CircleCheck class="size-8" aria-hidden="true" />
      <p tabindex="-1" class="outline-none">Nothing to review.</p>
    </div>
  </div>
</template>
