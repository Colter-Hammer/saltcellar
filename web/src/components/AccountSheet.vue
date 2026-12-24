<script setup lang="ts">
// Picks the other account of a transfer (docs/spec/m3-categorization-review.md#transfers-screen):
// for Review's Transfer any other account, for a lone leg the balances-only ones; closed ones last
// *(agent)*. Phone: a sheet; desktop: a dialog. It opens from the slot's button and closes on a pick.
import {
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogOverlay,
  DialogPortal,
  DialogRoot,
  DialogTitle,
  DialogTrigger,
} from 'reka-ui'
import { computed, ref } from 'vue'
import { useAccounts } from '@/api/accounts'

const props = defineProps<{
  /** What the transfer is, like the payee. */
  about: string
  /** The transaction's: negative is money out, which went to the account. */
  minor: number
  /** Its account, which isn't offered. */
  own: number
  balancesOnly?: boolean
  /** The button does nothing: a pick now would be lost. */
  disabled?: boolean
}>()
const emit = defineEmits<{ pick: [accountId: number] }>()

const accounts = useAccounts()
const open = ref(false)
const offered = computed(() =>
  (accounts.data.value?.accounts ?? [])
    .filter((a) => a.id !== props.own && (a.balances_only || !props.balancesOnly))
    .sort((a, b) => Number(a.closed) - Number(b.closed)),
)

function onOpen(wanted: boolean) {
  open.value = wanted && !props.disabled
}

function pick(accountId: number) {
  open.value = false
  emit('pick', accountId)
}
</script>

<template>
  <DialogRoot :open="open" @update:open="onOpen">
    <DialogTrigger as-child>
      <slot />
    </DialogTrigger>
    <DialogPortal>
      <DialogOverlay class="fixed inset-0 z-50 bg-black/40" />
      <DialogContent
        class="fixed inset-x-0 bottom-0 z-50 flex max-h-[85dvh] flex-col gap-3 rounded-t-2xl border bg-background p-4 pb-[max(1rem,env(safe-area-inset-bottom))] lg:inset-auto lg:top-1/2 lg:left-1/2 lg:max-h-[70dvh] lg:w-full lg:max-w-md lg:-translate-x-1/2 lg:-translate-y-1/2 lg:rounded-2xl"
      >
        <div class="flex items-center justify-between gap-2">
          <DialogTitle class="font-semibold">
            {{ minor < 0 ? 'Transfer to which account?' : 'Transfer from which account?' }}
          </DialogTitle>
          <DialogClose class="rounded-md px-2 py-1 text-sm hover:bg-accent">Cancel</DialogClose>
        </div>
        <DialogDescription class="truncate text-muted-foreground">{{ about }}</DialogDescription>
        <p v-if="accounts.isError.value" role="alert" class="text-destructive">
          {{ accounts.error.value?.message }}
        </p>
        <p v-else-if="accounts.isSuccess.value && offered.length === 0">
          {{
            balancesOnly
              ? 'No account holds balances only. Add the account under Accounts and set it to balances only.'
              : 'There’s no other account.'
          }}
        </p>
        <ul v-else aria-label="Accounts" class="flex min-h-0 flex-col gap-2 overflow-y-auto">
          <li v-for="account in offered" :key="account.id">
            <button
              type="button"
              class="flex min-h-row-touch w-full items-center gap-2 rounded-md border px-3 py-2 text-left hover:bg-accent"
              @click="pick(account.id)"
            >
              <span class="min-w-0 flex-1 break-words">{{ account.name }}</span>
              <span v-if="account.closed" class="text-sm text-muted-foreground">Closed</span>
            </button>
          </li>
        </ul>
      </DialogContent>
    </DialogPortal>
  </DialogRoot>
</template>
