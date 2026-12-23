<script setup lang="ts">
// The Review inbox (docs/spec/m3-categorization-review.md#review): the transactions waiting for a
// category, oldest first, each with why it's here. One opens in Transactions, where its category is
// set, until the one-at-a-time card takes this over *(agent)*.
import { CircleCheck } from '@lucide/vue'
import { computed } from 'vue'
import { useReviewInbox } from '@/api/review'
import Money from '@/components/Money.vue'
import { formatDate, useFormatting } from '@/lib/format'
import { payeeLabel } from '@/lib/transactions'

const inbox = useReviewInbox()
const formatting = useFormatting()
const items = computed(() => inbox.data.value?.pages.flatMap((page) => page.items) ?? [])
</script>

<template>
  <div class="flex max-w-2xl flex-col gap-4 p-4 lg:px-6">
    <p v-if="inbox.isError.value" role="alert" class="text-destructive">
      {{ inbox.error.value?.message }}
    </p>
    <div
      v-else-if="inbox.isSuccess.value && items.length === 0"
      class="flex flex-col items-center gap-2 py-16 text-muted-foreground"
    >
      <CircleCheck class="size-8" aria-hidden="true" />
      <p>Nothing to review.</p>
    </div>
    <ul v-if="items.length > 0" aria-label="Waiting for review" class="divide-y rounded-xl border">
      <li v-for="{ transaction, reason } in items" :key="transaction.id">
        <RouterLink
          :to="`/transactions/${String(transaction.id)}`"
          class="flex items-center gap-3 p-3 hover:bg-accent"
        >
          <span class="min-w-0 flex-1">
            <span class="block truncate">{{ payeeLabel(transaction) }}</span>
            <span class="block truncate text-xs text-muted-foreground">
              {{ formatDate(transaction.date, formatting) }} · {{ transaction.account }}
              <template v-if="reason">· {{ reason }}</template>
            </span>
          </span>
          <Money :minor="transaction.amount_minor" signed />
        </RouterLink>
      </li>
    </ul>
    <button
      v-if="inbox.hasNextPage.value"
      type="button"
      class="self-start rounded-md border px-3 py-1 disabled:opacity-50"
      :disabled="inbox.isFetchingNextPage.value"
      @click="inbox.fetchNextPage()"
    >
      Load more
    </button>
  </div>
</template>
