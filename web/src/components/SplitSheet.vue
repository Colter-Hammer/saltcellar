<script setup lang="ts">
// The split sheet (docs/spec/m3-categorization-review.md#review): a transaction's amount shared
// over lines of category and amount, each with an optional memo *(agent)*. Rest fills what's left
// into a line, Remaining counts down, and Save waits until the lines add up exactly. Phone: it
// rises from the bottom; desktop: a dialog. It opens from the slot's button, on any row that isn't
// a transfer leg; the lines start from the row each time.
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
import { computed, ref, watch } from 'vue'
import { ApiError } from '@/api/client'
import { type SplitLineEntry, useSetSplits } from '@/api/transactions'
import CategoryPicker from '@/components/CategoryPicker.vue'
import Money from '@/components/Money.vue'
import { useFormatting } from '@/lib/format'
import {
  blankLine,
  inDirection,
  readSplit,
  restAmount,
  type SplitLineFields,
  splitFieldsOf,
  type Splittable,
  splitRemaining,
} from '@/lib/split'
import { payeeLabel } from '@/lib/transactions'

const props = defineProps<{
  transaction: Splittable
  /** Saves the lines in place of the sheet, which stays open and says why when it throws. */
  save?: (lines: SplitLineEntry[]) => Promise<void>
  /** The button does nothing. */
  disabled?: boolean
}>()

const formatting = useFormatting()
const setSplits = useSetSplits()
const saving = ref(false)
const open = ref(false)
const lines = ref<SplitLineFields[]>([])
const failure = ref('')

const total = computed(() => props.transaction.amount_minor)
const remaining = computed(() => splitRemaining(lines.value, total.value, formatting.value))
/** What the API takes, or what's still missing, in words. */
const read = computed(() => readSplit(lines.value, total.value, formatting.value))

watch(open, (opened) => {
  if (!opened) return
  lines.value = splitFieldsOf(props.transaction, formatting.value)
  failure.value = ''
})
// A failure goes once the lines change.
watch(lines, () => (failure.value = ''), { deep: true })

function fillRest(line: SplitLineFields) {
  line.amount = restAmount(line, lines.value, total.value, formatting.value)
}

function onOpen(wanted: boolean) {
  open.value = wanted && !props.disabled
}

async function submit() {
  if (typeof read.value === 'string' || saving.value) return
  failure.value = ''
  saving.value = true
  try {
    if (props.save) await props.save(read.value)
    else await setSplits.mutateAsync({ id: props.transaction.id, lines: read.value })
    open.value = false
  } catch (error) {
    failure.value = error instanceof ApiError ? error.message : 'Something went wrong.'
  } finally {
    saving.value = false
  }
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
        class="fixed inset-x-0 bottom-0 z-50 flex max-h-[85dvh] flex-col gap-3 rounded-t-2xl border bg-background p-4 pb-[max(1rem,env(safe-area-inset-bottom))] lg:inset-auto lg:top-1/2 lg:left-1/2 lg:w-full lg:max-w-lg lg:-translate-x-1/2 lg:-translate-y-1/2 lg:rounded-2xl"
      >
        <div class="flex items-center justify-between gap-2">
          <DialogTitle class="font-semibold">Split transaction</DialogTitle>
          <DialogClose class="rounded-md px-2 py-1 text-sm hover:bg-accent">Cancel</DialogClose>
        </div>
        <DialogDescription class="flex items-center gap-2 text-muted-foreground">
          <span class="min-w-0 flex-1 truncate">{{ payeeLabel(transaction) }}</span>
          <Money :minor="total" signed />
        </DialogDescription>

        <form aria-label="Split" class="flex min-h-0 flex-col gap-3" @submit.prevent="submit">
          <div class="flex min-h-0 flex-col gap-3 overflow-y-auto">
            <fieldset
              v-for="(line, index) in lines"
              :key="index"
              class="flex min-w-0 flex-col gap-2 rounded-md border p-2"
            >
              <legend class="px-1 text-xs text-muted-foreground">Line {{ index + 1 }}</legend>
              <div class="flex items-center gap-2">
                <CategoryPicker
                  v-model="line.category"
                  :label="`Line ${String(index + 1)} category`"
                  placeholder="Choose a category…"
                />
                <button
                  v-if="lines.length > 1"
                  type="button"
                  class="ml-auto px-1 text-sm text-muted-foreground hover:underline"
                  :aria-label="`Remove line ${String(index + 1)}`"
                  @click="lines.splice(index, 1)"
                >
                  Remove
                </button>
              </div>
              <div class="flex items-center gap-2">
                <input
                  v-model="line.amount"
                  inputmode="decimal"
                  autocomplete="off"
                  placeholder="Amount"
                  :aria-label="`Line ${String(index + 1)} amount`"
                  class="w-24 rounded-md border px-2 py-1 tabular-nums"
                />
                <button
                  type="button"
                  class="rounded-md border px-3 py-1 disabled:opacity-50"
                  :aria-label="`Rest to line ${String(index + 1)}`"
                  :disabled="remaining === 0"
                  @click="fillRest(line)"
                >
                  Rest
                </button>
                <input
                  v-model="line.memo"
                  autocomplete="off"
                  placeholder="Memo"
                  :aria-label="`Line ${String(index + 1)} memo`"
                  class="min-w-0 flex-1 rounded-md border px-2 py-1"
                />
              </div>
            </fieldset>
          </div>
          <button
            type="button"
            class="self-start rounded-md border px-3 py-1"
            @click="lines.push(blankLine())"
          >
            Add a line
          </button>
          <div class="flex items-center gap-3 border-t pt-3">
            <div class="min-w-0 flex-1">
              <p class="flex items-center gap-2" data-testid="split-remaining">
                Remaining: <Money :minor="inDirection(remaining, total)" />
              </p>
              <p v-if="typeof read === 'string'" class="text-sm text-muted-foreground">
                {{ read }}
              </p>
            </div>
            <button
              type="submit"
              class="rounded-md bg-primary px-3 py-1 text-primary-foreground disabled:opacity-50"
              :disabled="typeof read === 'string' || saving"
            >
              Save split
            </button>
          </div>
          <p v-if="failure" role="alert" class="text-destructive">{{ failure }}</p>
        </form>
      </DialogContent>
    </DialogPortal>
  </DialogRoot>
</template>
