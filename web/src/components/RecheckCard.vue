<script setup lang="ts">
// One payee's likely slips (docs/spec/m3-categorization-review.md#history-re-check): Fix all or
// Keep all, or One by one, which lists them to fix or keep each. History opens the payee's
// transactions with these marked.
import { computed, ref } from 'vue'
import { RouterLink } from 'vue-router'
import type { RecheckPayee, RecheckRow, SlipDecision } from '@/api/historyRecheck'
import GroupMark from '@/components/GroupMark.vue'
import Money from '@/components/Money.vue'
import { formatDate, useFormatting } from '@/lib/format'
import { otherwiseWords } from '@/lib/historyRecheck'

const props = defineProps<{
  payee: RecheckPayee
  categories: ReadonlyMap<number, string>
  /** Something is being saved, or just was: presses do nothing. */
  waits: boolean
}>()
const emit = defineEmits<{ decide: [decision: SlipDecision, rows: readonly RecheckRow[]] }>()

const formatting = useFormatting()
const listed = ref(false)
const id = computed(() => `recheck-${String(props.payee.payee_id)}`)
const usual = computed(() => name(props.payee.usual_category_id))

function name(category: number): string {
  return props.categories.get(category) ?? 'Unknown'
}

function decide(decision: SlipDecision, rows: readonly RecheckRow[]) {
  if (!props.waits) emit('decide', decision, rows)
}

const button =
  'min-h-row-touch rounded-md border px-3 py-1 hover:bg-accent aria-disabled:opacity-50 lg:min-h-0'
const primary =
  'min-h-row-touch rounded-md bg-primary px-3 py-1 font-medium text-primary-foreground aria-disabled:opacity-50 lg:min-h-0'
</script>

<template>
  <section
    :aria-labelledby="id"
    class="flex flex-col gap-3 rounded-2xl border bg-card p-4 shadow-(--shadow-card)"
  >
    <div class="flex items-baseline gap-3">
      <h2
        :id="id"
        tabindex="-1"
        class="min-w-0 flex-1 scroll-mt-16 scroll-mb-24 text-lg font-semibold break-words outline-none"
      >
        {{ payee.payee }}
      </h2>
      <RouterLink
        :to="{
          path: '/transactions',
          query: { payee: String(payee.payee_id), likely_slips: 'true' },
        }"
        :aria-describedby="id"
        class="inline-flex shrink-0 items-center underline"
      >
        History
      </RouterLink>
    </div>
    <p>
      Usually <span class="font-medium">{{ usual }}</span> ({{ payee.usual_rows }} of
      {{ payee.categorized_rows }}). {{ otherwiseWords(payee) }}
    </p>
    <div class="flex flex-wrap gap-2">
      <button
        type="button"
        :class="primary"
        :aria-describedby="id"
        :aria-disabled="waits"
        @click="decide('fix', payee.flagged)"
      >
        Fix all → {{ usual }}
      </button>
      <button
        type="button"
        :class="button"
        :aria-describedby="id"
        :aria-disabled="waits"
        @click="decide('keep', payee.flagged)"
      >
        Keep all
      </button>
      <button
        type="button"
        :class="button"
        :aria-describedby="id"
        :aria-expanded="listed"
        @click="listed = !listed"
      >
        One by one
      </button>
    </div>
    <ul v-if="listed" :aria-label="`${payee.payee} slips`" class="divide-y rounded-lg border">
      <li
        v-for="row in payee.flagged"
        :key="row.id"
        class="flex flex-wrap items-center gap-x-3 gap-y-2 px-3 py-2"
      >
        <div
          :id="`${id}-${String(row.id)}`"
          tabindex="-1"
          data-slip
          class="flex min-w-48 scroll-mt-16 scroll-mb-24 flex-1 flex-col outline-none"
        >
          <span class="flex justify-between gap-3">
            <span>{{ formatDate(row.date, formatting) }}</span>
            <Money :minor="row.amount_minor" signed />
          </span>
          <span class="flex flex-wrap items-center gap-x-1.5 text-sm text-muted-foreground">
            <GroupMark :category="row.category_id" dot-only />
            {{ name(row.category_id) }} →
            <GroupMark :category="payee.usual_category_id" dot-only />
            {{ usual }}
          </span>
        </div>
        <div class="flex gap-2">
          <button
            type="button"
            :class="primary"
            :aria-describedby="`${id}-${String(row.id)}`"
            :aria-disabled="waits"
            @click="decide('fix', [row])"
          >
            Fix
          </button>
          <button
            type="button"
            :class="button"
            :aria-describedby="`${id}-${String(row.id)}`"
            :aria-disabled="waits"
            @click="decide('keep', [row])"
          >
            Keep
          </button>
        </div>
      </li>
    </ul>
  </section>
</template>
