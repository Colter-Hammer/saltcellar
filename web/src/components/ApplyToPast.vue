<script setup lang="ts">
// **Apply to N past transactions?**, asked once a rule is saved
// (docs/spec/m3-categorization-review.md#4-rules).
import { onMounted, useTemplateRef } from 'vue'
import { useApplyToPast } from '@/api/rules'
import { countTransactions } from '@/lib/ruleForm'

const props = defineProps<{ id: number; name: string; count: number }>()
const emit = defineEmits<{ done: [message: string]; dismiss: [] }>()

const apply = useApplyToPast()
const box = useTemplateRef<HTMLDivElement>('box')
onMounted(() => {
  box.value?.focus({ preventScroll: true })
  box.value?.scrollIntoView({ block: 'center' })
})

async function confirm() {
  const { id, name } = props
  try {
    // The server's own count: a sync may have brought more since it was asked.
    const changed = await apply.mutateAsync(id)
    emit('done', `Applied ${name} to ${countTransactions(changed)}.`)
  } catch {
    // Shown in the question.
  }
}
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
    <p v-if="apply.isError.value" role="alert" class="text-destructive">
      {{ apply.error.value?.message }}
    </p>
    <div class="flex flex-wrap gap-2">
      <button
        type="button"
        class="rounded-md bg-primary px-3 py-2 font-medium text-primary-foreground disabled:opacity-50"
        :disabled="apply.isPending.value"
        @click="confirm"
      >
        Apply
      </button>
      <button
        type="button"
        class="rounded-md border px-3 py-2 disabled:opacity-50"
        :disabled="apply.isPending.value"
        @click="emit('dismiss')"
      >
        Not now
      </button>
    </div>
  </div>
</template>
