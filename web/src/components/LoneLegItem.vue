<script setup lang="ts">
// One lone leg on the Transfers screen: the transaction (which opens its detail), why it's here,
// and its two choices. It only says what was chosen; the screen does it.
import { computed } from 'vue'
import type { LoneLeg } from '@/api/transfers'
import AccountSheet from '@/components/AccountSheet.vue'
import CategorySheet from '@/components/CategorySheet.vue'
import Money from '@/components/Money.vue'
import { formatDate, useFormatting } from '@/lib/format'

const props = defineProps<{ lone: LoneLeg; saving: boolean }>()
const emit = defineEmits<{ category: [categoryId: number]; transfer: [accountId: number] }>()

const formatting = useFormatting()
const name = computed(() => props.lone.transaction.payee ?? props.lone.transaction.raw_description)
const direction = computed(() =>
  props.lone.transaction.amount_minor < 0 ? 'Transfer to…' : 'Transfer from…',
)
</script>

<template>
  <li class="flex flex-col gap-3 p-4">
    <h3 tabindex="-1" class="font-medium break-words outline-none">{{ name }}</h3>
    <RouterLink
      :to="`/transactions/${String(lone.transaction.transaction_id)}`"
      class="flex min-h-row-touch items-center gap-3 rounded-lg border px-3 py-2 hover:bg-accent"
    >
      <span class="flex min-w-0 flex-1 flex-col">
        <span class="truncate">{{ lone.transaction.raw_description }}</span>
        <span class="text-xs text-muted-foreground">
          {{ formatDate(lone.transaction.date, formatting) }} · {{ lone.account }}
        </span>
      </span>
      <Money :minor="lone.transaction.amount_minor" signed class="shrink-0" />
    </RouterLink>
    <p v-if="lone.reason" class="text-sm">
      <span class="text-muted-foreground">Why it’s here:</span> {{ lone.reason }}
    </p>
    <div class="flex flex-wrap gap-2">
      <CategorySheet :about="name" :disabled="saving" @pick="emit('category', $event)">
        <button
          type="button"
          class="min-h-row-touch rounded-md border px-3 py-1 hover:bg-accent lg:min-h-0"
          :class="{ 'opacity-50': saving }"
          :aria-label="`Pick a category: ${name}`"
          :aria-disabled="saving"
        >
          Pick a category
        </button>
      </CategorySheet>
      <AccountSheet
        :about="name"
        :minor="lone.transaction.amount_minor"
        :own="lone.account_id"
        balances-only
        :disabled="saving"
        @pick="emit('transfer', $event)"
      >
        <button
          type="button"
          class="min-h-row-touch rounded-md border px-3 py-1 hover:bg-accent lg:min-h-0"
          :class="{ 'opacity-50': saving }"
          :aria-label="`${direction} ${name}`"
          :aria-disabled="saving"
        >
          {{ direction }}
        </button>
      </AccountSheet>
    </div>
  </li>
</template>
