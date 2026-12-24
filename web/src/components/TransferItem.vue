<script setup lang="ts">
// One transfer on the Transfers screen: the two accounts, each side's transaction (which opens its
// detail), and what can be done about it, in the slot.
import { computed } from 'vue'
import type { Transfer } from '@/api/transfers'
import Money from '@/components/Money.vue'
import { formatDate, useFormatting } from '@/lib/format'

const props = defineProps<{ transfer: Transfer }>()

const formatting = useFormatting()
const sides = computed(() => [
  { account: props.transfer.from_account, leg: props.transfer.from },
  { account: props.transfer.to_account, leg: props.transfer.to },
])
const problem = computed(() => {
  if (!props.transfer.mismatch) return ''
  return sides.value.some(({ leg }) => leg === null)
    ? 'One side is gone.'
    : 'The amounts no longer match.'
})
</script>

<template>
  <li class="flex flex-col gap-3 p-4">
    <h3 tabindex="-1" class="font-medium break-words outline-none">
      {{ transfer.from_account }} <span aria-hidden="true">→</span><span class="sr-only">to</span>
      {{ transfer.to_account }}
    </h3>
    <p v-if="problem" class="text-sm text-destructive">{{ problem }}</p>
    <ul class="flex flex-col divide-y rounded-lg border">
      <li v-for="({ account, leg }, side) in sides" :key="side">
        <RouterLink
          v-if="leg"
          :to="`/transactions/${String(leg.transaction_id)}`"
          class="flex min-h-row-touch items-center gap-3 px-3 py-2 hover:bg-accent"
        >
          <span class="flex min-w-0 flex-1 flex-col">
            <span class="truncate">{{ leg.payee ?? leg.raw_description }}</span>
            <span class="text-xs text-muted-foreground">
              {{ formatDate(leg.date, formatting) }} · {{ account }}
            </span>
          </span>
          <Money :minor="leg.amount_minor" signed class="shrink-0" />
        </RouterLink>
        <p v-else class="px-3 py-2 text-sm text-muted-foreground">
          No transaction in {{ account }}{{ transfer.mismatch ? ' any more' : '' }}.
        </p>
      </li>
    </ul>
    <div class="flex flex-wrap gap-2"><slot /></div>
  </li>
</template>
