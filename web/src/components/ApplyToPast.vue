<script setup lang="ts">
// **Apply to N past transactions?**, asked once a rule is saved
// (docs/spec/m3-categorization-review.md#4-rules).
import { onMounted, useTemplateRef } from 'vue'
import { countTransactions } from '@/lib/ruleForm'

defineProps<{
  name: string
  count: number
  /** It's being applied. */
  busy: boolean
  /** Why it couldn't be. */
  failure?: string | undefined
}>()
const emit = defineEmits<{ apply: []; dismiss: [] }>()

const box = useTemplateRef<HTMLDivElement>('box')
onMounted(() => {
  box.value?.focus({ preventScroll: true })
  box.value?.scrollIntoView({ block: 'center' })
})
</script>

<template>
  <div
    ref="box"
    role="group"
    tabindex="-1"
    aria-labelledby="apply-past-question"
    aria-describedby="apply-past-effect"
    class="flex flex-col gap-2 rounded-md border p-3 text-sm"
  >
    <p id="apply-past-question" class="font-medium break-words">
      Saved {{ name }}. Apply to {{ countTransactions(count, 'past') }}?
    </p>
    <p id="apply-past-effect" class="text-muted-foreground">
      Only uncategorized and auto-categorized ones. A category someone chose stays. This can’t be
      undone.
    </p>
    <p v-if="failure" role="alert" class="text-destructive">{{ failure }}</p>
    <div class="flex flex-wrap gap-2">
      <button
        type="button"
        class="rounded-md bg-primary px-3 py-2 font-medium text-primary-foreground disabled:opacity-50"
        :disabled="busy"
        @click="emit('apply')"
      >
        Apply
      </button>
      <button
        type="button"
        class="rounded-md border px-3 py-2 disabled:opacity-50"
        :disabled="busy"
        @click="emit('dismiss')"
      >
        Not now
      </button>
    </div>
  </div>
</template>
