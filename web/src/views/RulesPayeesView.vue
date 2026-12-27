<script setup lang="ts">
// Settings › Rules & payees (docs/spec/m3-categorization-review.md#rules--payees): the
// suggested rules (none until the app suggests them), the rules, then the payees, searched by name,
// each with its review setting, saved as soon as it's picked. A payee's name opens its aliases and
// the merge; a look-alike is offered under it.
import { ChevronRight } from '@lucide/vue'
import { computed, nextTick, ref, useTemplateRef } from 'vue'
import { type Payee, type ReviewMode, useSetReviewMode } from '@/api/payees'
import { usePayees } from '@/api/transactions'
import PayeeDetail from '@/components/PayeeDetail.vue'
import RulesSection from '@/components/RulesSection.vue'
import { closestLookAlike, MODE_LABELS, searchPayees } from '@/lib/payees'

const MODES = Object.entries(MODE_LABELS) as [ReviewMode, string][]

const payees = usePayees()
const save = useSetReviewMode()
const search = ref('')

const all = computed(() => payees.data.value ?? [])
const shown = computed(() => searchPayees(all.value, search.value))

// The payee that's open; `confirming` when it was opened from its look-alike's Merge.
const open = ref<{ id: number; confirming: boolean }>()
const merged = ref('')
const status = useTemplateRef<HTMLParagraphElement>('status')

function toggle(id: number) {
  open.value = open.value?.id === id ? undefined : { id, confirming: false }
}

/** The older payee this one looks like, if it's still there. */
function lookAlike(payee: Payee): Payee | undefined {
  return closestLookAlike(payee.look_alikes, all.value)
}

/** Says what moved, and moves focus and the screen there. */
async function onMerged(message: string) {
  open.value = undefined
  merged.value = message
  await nextTick()
  status.value?.focus({ preventScroll: true })
  status.value?.scrollIntoView({ block: 'center' })
}

function pick(id: number, event: Event) {
  const { value } = event.target as HTMLSelectElement
  save.mutate({ id, mode: value as ReviewMode })
}
</script>

<template>
  <div class="flex flex-col gap-8 p-4 lg:max-w-2xl lg:px-6">
    <section aria-labelledby="suggested-rules-heading" class="flex flex-col gap-3">
      <h2 id="suggested-rules-heading" class="text-lg font-semibold">Suggested rules</h2>
      <p class="text-sm text-muted-foreground">No suggestions yet.</p>
    </section>
    <RulesSection />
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

      <!-- Always here, so a screen reader hears what arrives in it. -->
      <p ref="status" role="status" tabindex="-1" class="text-sm" :class="{ 'sr-only': !merged }">
        {{ merged }}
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
          <li v-for="payee in shown" :key="payee.id" class="flex flex-col gap-2 p-3">
            <div class="flex items-center gap-3">
              <button
                type="button"
                class="flex min-h-row-touch min-w-0 flex-1 items-center gap-2 text-left lg:min-h-0"
                :aria-expanded="open?.id === payee.id"
                @click="toggle(payee.id)"
              >
                <ChevronRight
                  class="size-4 shrink-0 text-muted-foreground transition-transform"
                  :class="{ 'rotate-90': open?.id === payee.id }"
                  aria-hidden="true"
                />
                <span class="min-w-0 break-words">{{ payee.name }}</span>
              </button>
              <select
                :value="payee.review_mode"
                :aria-label="`Review setting for ${payee.name}`"
                class="shrink-0 rounded-md border bg-background px-2 py-2"
                @change="pick(payee.id, $event)"
              >
                <option v-for="[mode, label] in MODES" :key="mode" :value="mode">
                  {{ label }}
                </option>
              </select>
            </div>
            <p
              v-if="lookAlike(payee) && open?.id !== payee.id"
              class="flex flex-wrap items-center gap-2 pl-6 text-sm text-muted-foreground"
            >
              Same as {{ lookAlike(payee)?.name }}?
              <button
                type="button"
                class="min-h-row-touch lg:min-h-0 rounded-md border px-3 py-1 font-medium text-foreground"
                :aria-label="`Merge ${payee.name} into ${lookAlike(payee)?.name}`"
                @click="open = { id: payee.id, confirming: true }"
              >
                Merge
              </button>
            </p>
            <PayeeDetail
              v-if="open?.id === payee.id"
              :payee="payee"
              :payees="all"
              :suggested="lookAlike(payee)?.id"
              :confirming="open.confirming"
              :on-merged="onMerged"
            />
          </li>
        </ul>
      </template>
    </section>
  </div>
</template>
