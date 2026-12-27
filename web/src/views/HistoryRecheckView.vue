<script setup lang="ts">
// History re-check (docs/spec/m3-categorization-review.md#history-re-check): a card per payee whose
// past transactions include likely slips. Opening the screen runs it; nothing changes until a
// person fixes or keeps. A rule the fixes suggest is offered before the rest *(agent)*.
import { CircleCheck } from '@lucide/vue'
import { computed, nextTick, ref } from 'vue'
import { useCategories } from '@/api/categories'
import { ApiError } from '@/api/client'
import {
  type RecheckPayee,
  type RecheckRow,
  type SlipDecision,
  useDecideSlips,
  useHistoryRecheck,
} from '@/api/historyRecheck'
import MakeRuleCard from '@/components/MakeRuleCard.vue'
import RecheckCard from '@/components/RecheckCard.vue'
import { decidedWords } from '@/lib/historyRecheck'
import { categoryNames } from '@/lib/rules'
import { useOffered } from '@/lib/ruleSuggestions'
import { useSettle } from '@/lib/settling'

const recheck = useHistoryRecheck()
const categories = useCategories()
const deciding = useDecideSlips()
const payees = computed(() => recheck.data.value ?? [])
const names = computed(() => categoryNames(categories.data.value?.groups))
const unloaded = computed(() => recheck.error.value ?? categories.error.value)

const said = ref('')
const failure = ref('')
const screen = ref<HTMLElement>()
/** The payee last decided on, whose new suggestions come before the other cards. */
const decidedPayee = ref<number>()
const offer = useOffered(() => decidedPayee.value)
// Cards and rows move up into the place of the one decided.
const { settling, settle } = useSettle()
// Set at once, where the mutation's own `isPending` comes a tick late for a second press.
const saving = ref(false)
const waits = computed(() => saving.value || settling.value)

/**
 * The pressed button may have gone with its card or row: the focus goes to what took its place, or
 * the last, or what was said. Not to a button, which a second press would set off *(agent)*.
 */
async function focusAt(card: number, row = 0) {
  await nextTick()
  const root = screen.value
  const pick = (all: readonly HTMLElement[], index: number) => all[Math.min(index, all.length - 1)]
  const rule = root?.querySelector<HTMLElement>('[aria-label="Make a rule"] h2')
  const payee = decidedPayee.value
  const cards = [...(root?.querySelectorAll<HTMLElement>('[data-payee]') ?? [])]
  const same = cards.find(({ dataset }) => dataset.payee === String(payee))
  const next =
    rule ??
    (same && pick([...same.querySelectorAll<HTMLElement>('[data-slip]')], row)) ??
    (same ?? pick(cards, card))?.querySelector<HTMLElement>('h2') ??
    root?.querySelector<HTMLElement>('[role="status"]')
  next?.focus()
}

async function decide(payee: RecheckPayee, decision: SlipDecision, rows: readonly RecheckRow[]) {
  if (waits.value) return
  const card = payees.value.indexOf(payee)
  const row = rows[0] ? payee.flagged.indexOf(rows[0]) : 0
  saving.value = true
  said.value = ''
  failure.value = ''
  decidedPayee.value = payee.payee_id
  offer.clear()
  try {
    // Settles once the re-check and the suggestions have reloaded.
    await deciding.mutateAsync({ decision, payee, rows })
    said.value = decidedWords(
      decision,
      payee.payee,
      rows.length,
      names.value.get(payee.usual_category_id) ?? '',
    )
    offer.offerNew()
  } catch (error) {
    failure.value = error instanceof ApiError ? error.message : 'Something went wrong.'
    // At the top, where it says why.
    settle()
    await nextTick()
    screen.value?.querySelector<HTMLElement>('[role="alert"]')?.focus()
    return
  } finally {
    saving.value = false
  }
  settle()
  await focusAt(card, row)
}

/** The suggested rule is settled, or left for later: back to the cards. */
function ruled(message: string) {
  said.value = message
  offer.next()
  settle()
  return focusAt(0)
}

function hold(on: boolean) {
  offer.hold(on)
  // Put away after it was settled elsewhere: there's no card to go back to.
  if (!offer.current.value) return ruled('')
}
</script>

<template>
  <div ref="screen" class="flex flex-col gap-4 p-4 lg:max-w-2xl lg:px-6">
    <p class="text-sm text-muted-foreground">
      Past transactions whose category isn’t their payee’s usual one. Nothing changes until you say
      so.
    </p>
    <!-- Always here, so a screen reader hears what arrives in it. -->
    <div :class="{ 'sr-only': !said && !failure }">
      <p role="status" tabindex="-1" class="scroll-mt-16 outline-none">{{ said }}</p>
      <p
        v-if="failure"
        role="alert"
        tabindex="-1"
        class="scroll-mt-16 text-destructive outline-none"
      >
        {{ failure }}
      </p>
    </div>
    <p v-if="unloaded" role="alert" class="text-destructive">{{ unloaded.message }}</p>

    <MakeRuleCard
      v-if="offer.current.value"
      :key="offer.current.value.id"
      :suggestion="offer.current.value"
      @hold="hold"
      @done="ruled"
    />
    <template v-if="recheck.data.value && categories.data.value">
      <!-- Hidden rather than gone under a suggested rule, so an open One by one stays open. -->
      <RecheckCard
        v-for="payee in payees"
        v-show="!offer.current.value"
        :key="payee.payee_id"
        :data-payee="payee.payee_id"
        :payee="payee"
        :categories="names"
        :waits="waits"
        @decide="(decision, rows) => decide(payee, decision, rows)"
      />
      <div
        v-if="payees.length === 0 && !offer.current.value"
        class="flex flex-col items-center gap-2 py-16 text-muted-foreground"
      >
        <CircleCheck class="size-8" aria-hidden="true" />
        <p>No likely slips in your history.</p>
      </div>
    </template>
    <p v-else-if="!unloaded" class="text-sm text-muted-foreground">Checking your history…</p>
  </div>
</template>
