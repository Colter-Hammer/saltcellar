<script setup lang="ts">
// An open payee on Settings › Rules & payees: its aliases, to add to or take from, and merging it
// into another payee, which asks first since it can't be undone
// (docs/spec/m3-categorization-review.md#rules--payees).
import { X } from '@lucide/vue'
import { computed, nextTick, ref, useTemplateRef, watch } from 'vue'
import { ApiError } from '@/api/client'
import { type Payee, usePayeeAliases, usePayeeEdits } from '@/api/payees'
import SearchSelect from '@/components/SearchSelect.vue'
import { MODE_LABELS } from '@/lib/payees'

const props = defineProps<{
  payee: Payee
  payees: readonly Payee[]
  /** The look-alike to merge into, picked already. */
  suggested?: number | undefined
  /** Start at the merge's confirmation. */
  confirming: boolean
  /**
   * The payee was merged away; `message` says what moved. A prop, not an event: the reload takes
   * this component away before the merge resolves, and an unmounted one's events are dropped.
   */
  onMerged: (message: string) => void
}>()

const aliases = usePayeeAliases(() => props.payee.id)
const edits = usePayeeEdits()

const spelling = ref('')
const aliasFailure = ref('')
const mergeFailure = ref('')
const busy = ref(false)

const into = ref(props.suggested === undefined ? '' : String(props.suggested))
const asking = ref(props.confirming)
const others = computed(() =>
  props.payees
    .filter((other) => other.id !== props.payee.id)
    .map((other) => ({ value: String(other.id), label: other.name })),
)
const kept = computed(() => props.payees.find((other) => String(other.id) === into.value))

const confirmation = useTemplateRef<HTMLDivElement>('confirmation')
const opener = useTemplateRef<HTMLButtonElement>('opener')
// Opening the confirmation moves focus there and brings it into view. It waits for the
// spellings, which load above it and would push it off the screen.
watch(
  [confirmation, aliases.isPending],
  ([box, loading]) => {
    if (!box || loading) return
    box.focus({ preventScroll: true })
    box.scrollIntoView({ block: 'center' })
  },
  { flush: 'post' },
)

async function cancel() {
  asking.value = false
  await nextTick()
  opener.value?.focus()
}

/** Runs one change; what went wrong goes to `failure`, a field's message first. */
async function attempt(failure: typeof aliasFailure, change: () => Promise<void>) {
  failure.value = ''
  busy.value = true
  try {
    await change()
  } catch (error) {
    if (!(error instanceof ApiError)) throw error
    failure.value = Object.values(error.fields)[0] ?? error.message
  } finally {
    busy.value = false
  }
}

function add() {
  return attempt(aliasFailure, async () => {
    await edits.addAlias(props.payee.id, spelling.value)
    spelling.value = ''
  })
}

function remove(alias: string) {
  return attempt(aliasFailure, async () => {
    await edits.removeAlias(props.payee.id, alias)
  })
}

function merge() {
  const target = kept.value
  if (!target) return
  const { id, name } = props.payee
  return attempt(mergeFailure, async () => {
    const { transactions } = await edits.merge(id, target.id)
    const moved = transactions === 1 ? '1 transaction' : `${String(transactions)} transactions`
    props.onMerged(`Merged ${name} into ${target.name}: ${moved} moved.`)
  })
}
</script>

<template>
  <div class="flex flex-col gap-4 pl-6">
    <section :aria-label="`Spellings of ${payee.name}`" class="flex flex-col gap-2">
      <h3 class="text-sm font-medium">Spellings</h3>
      <p class="text-sm text-muted-foreground">
        New transactions whose bank text reads like one of these are filed under {{ payee.name }}.
      </p>
      <p v-if="aliases.isError.value" role="alert" class="text-sm text-destructive">
        {{ aliases.error.value?.message }}
      </p>
      <p
        v-if="aliases.isSuccess.value && aliases.data.value?.length === 0"
        class="text-sm text-muted-foreground"
      >
        No spellings yet.
      </p>
      <ul v-else class="flex flex-col">
        <li v-for="alias in aliases.data.value" :key="alias" class="flex items-center gap-2">
          <span class="min-w-0 flex-1 break-words">{{ alias }}</span>
          <button
            type="button"
            class="inline-flex min-h-row-touch min-w-row-touch items-center justify-center rounded-md text-muted-foreground hover:bg-accent lg:min-h-8 lg:min-w-8"
            :aria-label="`Remove spelling ${alias}`"
            :disabled="busy"
            @click="remove(alias)"
          >
            <X class="size-4" aria-hidden="true" />
          </button>
        </li>
      </ul>
      <form class="flex gap-2" @submit.prevent="add">
        <input
          v-model="spelling"
          type="text"
          aria-label="New spelling"
          placeholder="Bank text"
          autocomplete="off"
          class="min-w-0 flex-1 rounded-md border px-3 py-2"
        />
        <button
          type="submit"
          class="min-h-row-touch lg:min-h-0 rounded-md border px-3 py-2 font-medium"
          :disabled="busy"
        >
          Add
        </button>
      </form>
      <p v-if="aliasFailure" role="alert" class="text-sm text-destructive">{{ aliasFailure }}</p>
    </section>

    <section
      v-if="others.length > 0"
      :aria-label="`Merge ${payee.name}`"
      class="flex flex-col gap-2"
    >
      <SearchSelect
        v-model="into"
        :name="`merge-${String(payee.id)}`"
        label="Merge into"
        :options="others"
        @update:model-value="asking = false"
      />
      <button
        v-if="!asking || !kept"
        ref="opener"
        type="button"
        class="min-h-row-touch lg:min-h-0 self-start rounded-md border px-3 py-2 font-medium disabled:opacity-50"
        :disabled="!kept"
        @click="asking = true"
      >
        Merge…
      </button>
      <div
        v-else
        ref="confirmation"
        role="group"
        tabindex="-1"
        :aria-label="`Confirm merging ${payee.name} into ${kept.name}`"
        :aria-describedby="`merge-${String(payee.id)}-effect`"
        class="flex flex-col gap-2 rounded-md border p-3"
      >
        <div :id="`merge-${String(payee.id)}-effect`" class="flex flex-col gap-2 text-sm">
          <p>
            {{ payee.name }}'s transactions and spellings move to {{ kept.name }}, and
            {{ payee.name }} is removed. This can't be undone.
          </p>
          <p v-if="kept.review_mode !== payee.review_mode" class="font-medium">
            {{ kept.name }}'s review setting, {{ MODE_LABELS[kept.review_mode] }}, applies.
            {{ payee.name }}'s, {{ MODE_LABELS[payee.review_mode] }}, is lost.
          </p>
        </div>
        <div class="flex flex-wrap gap-2">
          <button
            type="button"
            class="min-h-row-touch lg:min-h-0 rounded-md bg-primary px-3 py-2 font-medium text-primary-foreground"
            :disabled="busy"
            @click="merge"
          >
            Merge into {{ kept.name }}
          </button>
          <button
            type="button"
            class="min-h-row-touch lg:min-h-0 rounded-md border px-3 py-2"
            @click="cancel"
          >
            Cancel
          </button>
        </div>
      </div>
      <p v-if="mergeFailure" role="alert" class="text-sm text-destructive">{{ mergeFailure }}</p>
    </section>
  </div>
</template>
