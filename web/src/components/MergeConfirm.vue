<script setup lang="ts">
// What merging payee `from` into `into` does, asked before it's done since it can't be undone
// (docs/spec/m3-categorization-review.md#rules--payees).
import { useTemplateRef } from 'vue'
import type { Payee } from '@/api/payees'
import { MODE_LABELS } from '@/lib/payees'

defineProps<{ from: Payee; into: Payee; busy: boolean }>()
const emit = defineEmits<{ merge: []; cancel: [] }>()

const box = useTemplateRef<HTMLDivElement>('box')
defineExpose({
  /** Moves focus here and brings it into view. */
  show() {
    box.value?.focus({ preventScroll: true })
    box.value?.scrollIntoView({ block: 'center' })
  },
})
</script>

<template>
  <div
    ref="box"
    role="group"
    tabindex="-1"
    :aria-label="`Confirm merging ${from.name} into ${into.name}`"
    :aria-describedby="`merge-${String(from.id)}-effect`"
    class="flex flex-col gap-2 rounded-md border p-3"
  >
    <div :id="`merge-${String(from.id)}-effect`" class="flex flex-col gap-2 text-sm">
      <p>
        {{ from.name }}'s transactions and spellings move to {{ into.name }}, and {{ from.name }} is
        removed. This can't be undone.
      </p>
      <p v-if="into.review_mode !== from.review_mode" class="font-medium">
        {{ into.name }}'s review setting, {{ MODE_LABELS[into.review_mode] }}, applies.
        {{ from.name }}'s, {{ MODE_LABELS[from.review_mode] }}, is lost.
      </p>
    </div>
    <div class="flex flex-wrap gap-2">
      <button
        type="button"
        class="min-h-row-touch lg:min-h-0 rounded-md bg-primary px-3 py-2 font-medium text-primary-foreground"
        :disabled="busy"
        @click="emit('merge')"
      >
        Merge into {{ into.name }}
      </button>
      <button
        type="button"
        class="min-h-row-touch lg:min-h-0 rounded-md border px-3 py-2"
        @click="emit('cancel')"
      >
        Cancel
      </button>
    </div>
  </div>
</template>
