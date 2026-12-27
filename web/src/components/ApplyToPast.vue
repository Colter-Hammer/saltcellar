<script setup lang="ts">
// What follows saving a rule: **Apply to N past transactions?**
// (docs/spec/m3-categorization-review.md#4-rules). It counts them, asks if there are any, and says
// what came of it in `done`. Give each save a key of its own, so an earlier one's slow count is
// dropped.
import { nextTick, onMounted, ref, useTemplateRef } from 'vue'
import { countPastTransactions, useApplyToPast } from '@/api/rules'
import { countTransactions } from '@/lib/ruleForm'

const props = defineProps<{ id: number; name: string }>()
const emit = defineEmits<{ done: [message: string] }>()
/** The rule is being applied: nothing else should start, so the answer is seen. */
const busy = defineModel<boolean>('busy', { default: false })

const apply = useApplyToPast()
/** How many past transactions it would change, once there's something to ask. */
const count = ref(0)
const box = useTemplateRef<HTMLDivElement>('box')

onMounted(async () => {
  try {
    count.value = await countPastTransactions(props.id)
  } catch (error) {
    const why = error instanceof Error ? error.message : ''
    emit('done', `Saved ${props.name}, but its past transactions couldn’t be counted. ${why}`)
    return
  }
  if (count.value === 0) {
    emit('done', `Saved ${props.name}. It changes no past transactions.`)
    return
  }
  await nextTick()
  box.value?.focus({ preventScroll: true })
  box.value?.scrollIntoView({ block: 'center' })
})

async function confirm() {
  busy.value = true
  try {
    // The server's own count: a sync may have brought more since it was asked.
    const changed = await apply.mutateAsync(props.id)
    emit('done', `Applied ${props.name} to ${countTransactions(changed)}.`)
  } catch {
    // Shown in the question.
  } finally {
    busy.value = false
  }
}
</script>

<template>
  <div
    v-if="count > 0"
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
        :disabled="busy"
        @click="confirm"
      >
        Apply
      </button>
      <button
        type="button"
        class="rounded-md border px-3 py-2 disabled:opacity-50"
        :disabled="busy"
        @click="emit('done', `Saved ${name}.`)"
      >
        Not now
      </button>
    </div>
  </div>
</template>
