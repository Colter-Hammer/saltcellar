<script setup lang="ts">
// The Review inbox (docs/spec/m3-categorization-review.md#review), one transaction at a time,
// oldest first: a pick sets its category as the person's own choice and brings up the next.
import { CircleCheck } from '@lucide/vue'
import { computed, nextTick, ref, watch } from 'vue'
import { ApiError } from '@/api/client'
import { useReviewInbox } from '@/api/review'
import { useSetCategory } from '@/api/transactions'
import ReviewCard from '@/components/ReviewCard.vue'

const inbox = useReviewInbox()
const setCategory = useSetCategory()

/** Picked here, so not shown again even if the inbox couldn't be reloaded since. */
const picked = ref(new Set<number>())
const waiting = computed(() =>
  (inbox.data.value?.pages ?? [])
    .flatMap((page) => page.items)
    .filter(({ transaction }) => !picked.value.has(transaction.id)),
)

// The card stays put while its row waits: an older row arriving in a reload must not slide in
// under a finger about to pick *(agent)*.
const shownId = ref<number>()
const current = computed(
  () =>
    waiting.value.find(({ transaction }) => transaction.id === shownId.value) ?? waiting.value[0],
)
watch(
  () => current.value?.transaction.id,
  (id) => (shownId.value = id),
  { immediate: true },
)

const saving = ref(false)
const failure = ref<{ id: number; message: string }>()
const screen = ref<HTMLElement>()

async function pick(id: number, categoryId: number) {
  if (saving.value) return
  saving.value = true
  failure.value = undefined
  try {
    // Settles once the inbox has reloaded, so the next card's suggestions count this pick.
    await setCategory.mutateAsync({ id, categoryId })
    picked.value.add(id)
  } catch (error) {
    failure.value = {
      id,
      message: error instanceof ApiError ? error.message : 'Something went wrong.',
    }
  } finally {
    saving.value = false
  }
  // The pressed button went with its card: the focus goes to the next payee, or to the all-done
  // line *(agent)*.
  if (current.value?.transaction.id === id) return
  await nextTick()
  screen.value?.querySelector<HTMLElement>('[tabindex="-1"]')?.focus()
}
</script>

<template>
  <div ref="screen" class="mx-auto flex w-full max-w-lg flex-col gap-4 p-4 lg:py-10">
    <p v-if="inbox.isError.value" role="alert" class="text-destructive">
      {{ inbox.error.value?.message }}
    </p>
    <ReviewCard
      v-if="current"
      :key="current.transaction.id"
      :item="current"
      :saving="saving"
      :failure="failure?.id === current.transaction.id ? failure.message : undefined"
      @pick="pick(current.transaction.id, $event)"
    />
    <div
      v-else-if="inbox.isSuccess.value"
      class="flex flex-col items-center gap-2 py-16 text-muted-foreground"
    >
      <CircleCheck class="size-8" aria-hidden="true" />
      <p tabindex="-1" class="outline-none">Nothing to review.</p>
    </div>
  </div>
</template>
