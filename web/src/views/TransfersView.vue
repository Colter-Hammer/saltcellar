<script setup lang="ts">
// Transfers (docs/spec/m3-categorization-review.md#transfers-screen): the pairs the app wasn't sure
// about, to confirm or reject; the lone legs, to categorize or make a transfer with a balances-only
// account; and the recent transfers, which can be unmatched.
import { computed, nextTick, ref } from 'vue'
import { ApiError } from '@/api/client'
import { useSetCategory } from '@/api/transactions'
import {
  type LoneLeg,
  type Transfer,
  type TransferDecision,
  useDecideTransfer,
  useMakeTransfer,
  useTransfers,
} from '@/api/transfers'
import LoneLegItem from '@/components/LoneLegItem.vue'
import TransferItem from '@/components/TransferItem.vue'
import { categoryLabel } from '@/lib/transactions'

const transfers = useTransfers()
const decide = useDecideTransfer()
const setCategory = useSetCategory()
const makeTransfer = useMakeTransfer()
const saving = computed(
  () => decide.isPending.value || setCategory.isPending.value || makeTransfer.isPending.value,
)
const candidates = computed(() => transfers.data.value?.candidates ?? [])
const lone = computed(() => transfers.data.value?.lone ?? [])
const matched = computed(() => transfers.data.value?.matched ?? [])

const APART = 'What it held was categorized, or waits in Review or under Lone legs.'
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
async function focusAt(list: 'candidates' | 'lone' | 'matched', index: number) {
  await nextTick()
  const section = screen.value?.querySelector(`[aria-labelledby="${list}-heading"]`)
  const rows = section?.querySelectorAll<HTMLElement>('h3') ?? []
  const next = rows[Math.min(index, rows.length - 1)] ?? section?.querySelector('h2')
  next?.focus()
}

/** Runs one decision on row `index` of `list`, the only one at a time; it resolves to what it did. */
async function change(
  list: 'candidates' | 'lone' | 'matched',
  index: number,
  run: () => Promise<string>,
) {
  if (saving.value) return
  done.value = ''
  failure.value = ''
  try {
    // Settles once the lists have reloaded.
    done.value = await run()
    await focusAt(list, index)
  } catch (error) {
    failure.value = error instanceof ApiError ? error.message : 'Something went wrong.'
    // At the top, where it says why.
    await nextTick()
    screen.value?.querySelector<HTMLElement>('[role="alert"]')?.focus()
  }
}

function answer(transfer: Transfer, decision: TransferDecision) {
  const [list, rows] =
    decision === 'unmatch'
      ? (['matched', matched.value] as const)
      : (['candidates', candidates.value] as const)
  return change(list, rows.indexOf(transfer), async () => {
    await decide.mutateAsync({ id: transfer.id, decision })
    const outcome = `${OUTCOMES[decision]}: ${between(transfer)}.`
    return decision === 'confirm' ? outcome : `${outcome} ${APART}`
  })
}

/** Gives a lone leg its category, or the account it's a transfer with. */
function resolve(leg: LoneLeg, choice: { categoryId: number } | { accountId: number }) {
  const { transaction_id: id, payee, raw_description } = leg.transaction
  return change('lone', lone.value.indexOf(leg), async () => {
    const row = await ('categoryId' in choice
      ? setCategory.mutateAsync({ id, ...choice })
      : makeTransfer.mutateAsync({ id, ...choice }))
    return `${payee ?? raw_description}: ${categoryLabel(row)}.`
  })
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
                :disabled="saving"
                @click="answer(transfer, 'confirm')"
              >
                Confirm
              </button>
              <button
                type="button"
                class="min-h-row-touch rounded-md border px-3 py-1 hover:bg-accent disabled:opacity-50 lg:min-h-0"
                :aria-label="`Not a transfer: ${between(transfer)}`"
                :disabled="saving"
                @click="answer(transfer, 'reject')"
              >
                Not a transfer
              </button>
            </TransferItem>
          </ul>
        </template>
      </section>

      <section aria-labelledby="lone-heading" class="flex flex-col gap-3">
        <h2 id="lone-heading" tabindex="-1" class="text-lg font-semibold outline-none">
          Lone legs
        </h2>
        <p v-if="lone.length === 0" class="text-sm text-muted-foreground">
          No transfers missing their other side.
        </p>
        <template v-else>
          <p class="text-sm text-muted-foreground">
            Each looks like one side of a transfer, with no other side here. If the money was spent,
            pick a category. If it moved to or from an account that holds balances only, pick that
            account.
          </p>
          <ul aria-label="Lone legs" class="divide-y rounded-xl border">
            <LoneLegItem
              v-for="leg in lone"
              :key="leg.transaction.transaction_id"
              :lone="leg"
              :saving="saving"
              @category="resolve(leg, { categoryId: $event })"
              @transfer="resolve(leg, { accountId: $event })"
            />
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
              :disabled="saving"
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
