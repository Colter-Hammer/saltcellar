<script setup lang="ts">
// Transfers (docs/spec/m3-categorization-review.md#transfers-screen): the pairs the app wasn't sure
// about, to confirm or reject, and the recent matched ones, which can be unmatched.
import { computed, nextTick, ref } from 'vue'
import { ApiError } from '@/api/client'
import {
  type Transfer,
  type TransferDecision,
  useDecideTransfer,
  useTransfers,
} from '@/api/transfers'
import TransferItem from '@/components/TransferItem.vue'

const transfers = useTransfers()
const decide = useDecideTransfer()
const candidates = computed(() => transfers.data.value?.candidates ?? [])
const matched = computed(() => transfers.data.value?.matched ?? [])

const APART = 'Its two transactions were categorized or wait in Review.'
const OUTCOMES: Record<TransferDecision, string> = {
  confirm: 'Transfer confirmed',
  reject: 'Not a transfer',
  unmatch: 'Unmatched',
}

const done = ref('')
const failure = ref('')
const screen = ref<HTMLElement>()

function between(transfer: Transfer): string {
  return `${transfer.from_account} to ${transfer.to_account}`
}

/**
 * The pressed button goes with its row: the focus goes to the row that took its place, or the last,
 * or the section's heading, so a long list keeps its place. Not to a button, which a second press
 * would set off *(agent)*.
 */
async function focusAt(decision: TransferDecision, index: number) {
  await nextTick()
  const section = screen.value?.querySelector(
    `[aria-labelledby="${decision === 'unmatch' ? 'matched' : 'candidates'}-heading"]`,
  )
  const rows = section?.querySelectorAll<HTMLElement>('h3') ?? []
  const next = rows[Math.min(index, rows.length - 1)] ?? section?.querySelector('h2')
  next?.focus()
}

async function answer(transfer: Transfer, decision: TransferDecision) {
  if (decide.isPending.value) return
  const index = (decision === 'unmatch' ? matched : candidates).value.indexOf(transfer)
  done.value = ''
  failure.value = ''
  try {
    // Settles once the lists have reloaded.
    await decide.mutateAsync({ id: transfer.id, decision })
    const outcome = `${OUTCOMES[decision]}: ${between(transfer)}.`
    done.value = decision === 'confirm' ? outcome : `${outcome} ${APART}`
    await focusAt(decision, index)
  } catch (error) {
    failure.value = error instanceof ApiError ? error.message : 'Something went wrong.'
    // At the top, where it says why.
    await nextTick()
    screen.value?.querySelector<HTMLElement>('[role="alert"]')?.focus()
  }
}
</script>

<template>
  <div ref="screen" class="flex flex-col gap-6 p-4 lg:max-w-2xl lg:px-6">
    <!-- Always here, so a screen reader hears what arrives in it. -->
    <div :class="{ 'sr-only': !done && !failure }">
      <p role="status">{{ done }}</p>
      <p v-if="failure" role="alert" tabindex="-1" class="text-destructive outline-none">
        {{ failure }}
      </p>
    </div>
    <p v-if="transfers.isError.value" role="alert" class="text-destructive">
      {{ transfers.error.value?.message }}
    </p>

    <template v-if="transfers.data.value">
      <section aria-labelledby="candidates-heading" class="flex flex-col gap-3">
        <h2 id="candidates-heading" tabindex="-1" class="text-lg font-semibold outline-none">
          Transfer candidates
        </h2>
        <p v-if="candidates.length === 0" class="text-sm text-muted-foreground">
          No possible transfers to check.
        </p>
        <template v-else>
          <p class="text-sm text-muted-foreground">
            These look like money moved between your own accounts. Until you decide, neither side
            counts as spending.
          </p>
          <ul aria-label="Transfer candidates" class="divide-y rounded-xl border">
            <TransferItem v-for="transfer in candidates" :key="transfer.id" :transfer="transfer">
              <button
                type="button"
                class="min-h-row-touch rounded-md bg-primary px-3 py-1 text-primary-foreground disabled:opacity-50 lg:min-h-0"
                :aria-label="`Confirm ${between(transfer)}`"
                :disabled="decide.isPending.value"
                @click="answer(transfer, 'confirm')"
              >
                Confirm
              </button>
              <button
                type="button"
                class="min-h-row-touch rounded-md border px-3 py-1 hover:bg-accent disabled:opacity-50 lg:min-h-0"
                :aria-label="`Not a transfer: ${between(transfer)}`"
                :disabled="decide.isPending.value"
                @click="answer(transfer, 'reject')"
              >
                Not a transfer
              </button>
            </TransferItem>
          </ul>
        </template>
      </section>

      <section aria-labelledby="matched-heading" class="flex flex-col gap-3">
        <h2 id="matched-heading" tabindex="-1" class="text-lg font-semibold outline-none">
          Recent transfers
        </h2>
        <p v-if="matched.length === 0" class="text-sm text-muted-foreground">
          No matched transfers yet.
        </p>
        <ul v-else aria-label="Recent transfers" class="divide-y rounded-xl border">
          <TransferItem v-for="transfer in matched" :key="transfer.id" :transfer="transfer">
            <button
              type="button"
              class="min-h-row-touch rounded-md border px-3 py-1 hover:bg-accent disabled:opacity-50 lg:min-h-0"
              :aria-label="`Unmatch ${between(transfer)}`"
              :disabled="decide.isPending.value"
              @click="answer(transfer, 'unmatch')"
            >
              Unmatch
            </button>
          </TransferItem>
        </ul>
      </section>
    </template>
  </div>
</template>
