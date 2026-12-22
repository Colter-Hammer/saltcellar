<script setup lang="ts">
// Settings › Rules & payees (docs/spec/m3-categorization-review.md#rules--payees): for now the
// payees, searched by name, each with its review setting, saved as soon as it's picked. Suggested
// rules and rules go above the payees when they arrive.
import { computed, ref } from 'vue'
import { type ReviewMode, useSetReviewMode } from '@/api/payees'
import { usePayees } from '@/api/transactions'
import { searchPayees } from '@/lib/payees'

const MODES: { value: ReviewMode; label: string }[] = [
  { value: 'auto', label: 'Auto' },
  { value: 'always', label: 'Always review' },
  { value: 'never', label: 'Never review' },
]

const payees = usePayees()
const save = useSetReviewMode()
const search = ref('')

const all = computed(() => payees.data.value ?? [])
const shown = computed(() => searchPayees(all.value, search.value))

function pick(id: number, event: Event) {
  const { value } = event.target as HTMLSelectElement
  save.mutate({ id, mode: value as ReviewMode })
}
</script>

<template>
  <div class="flex flex-col gap-4 p-4 lg:max-w-2xl lg:px-6">
    <section aria-labelledby="payees-heading" class="flex flex-col gap-3">
      <h2 id="payees-heading" class="text-lg font-semibold">Payees</h2>
      <p class="text-sm text-muted-foreground">
        Auto files a payee's new transactions when it can. Always review sends every one to Review.
        Never review uses the usual category, even when past ones were mixed.
      </p>
      <p v-if="payees.isError.value" role="alert" class="text-sm text-destructive">
        {{ payees.error.value?.message }}
      </p>
      <p v-if="save.isError.value" role="alert" class="text-sm text-destructive">
        {{ save.error.value?.message }}
      </p>

      <p v-if="payees.isSuccess.value && all.length === 0" class="text-sm text-muted-foreground">
        No payees yet.
      </p>
      <template v-else-if="all.length > 0">
        <input
          v-model="search"
          type="search"
          aria-label="Search payees"
          placeholder="Search payees"
          class="rounded-md border px-3 py-2"
        />
        <p v-if="shown.length === 0" class="text-sm text-muted-foreground">No payees match.</p>
        <ul v-else aria-label="Payees" class="divide-y rounded-xl border">
          <li v-for="payee in shown" :key="payee.id" class="flex items-center gap-3 p-3">
            <span class="min-w-0 flex-1 break-words">{{ payee.name }}</span>
            <select
              :value="payee.review_mode"
              :aria-label="`Review setting for ${payee.name}`"
              class="shrink-0 rounded-md border bg-background px-2 py-2"
              @change="pick(payee.id, $event)"
            >
              <option v-for="mode in MODES" :key="mode.value" :value="mode.value">
                {{ mode.label }}
              </option>
            </select>
          </li>
        </ul>
      </template>
    </section>
  </div>
</template>
