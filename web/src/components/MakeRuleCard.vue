<script setup lang="ts">
// The **Make a rule?** card (docs/spec/m3-categorization-review.md#rule-suggestions), right after the
// action that brought the suggestion. Accept opens the rule in the card, filled in; once it's
// saved, the card offers it for the past transactions. Later leaves the suggestion in the list on
// Rules & payees *(agent)*. Give it the suggestion's id as its key.
import { computed, nextTick, ref, useTemplateRef } from 'vue'
import { ApiError } from '@/api/client'
import { type RuleSuggestion, useDismissSuggestion } from '@/api/ruleSuggestions'
import ApplyToPast from '@/components/ApplyToPast.vue'
import RuleForm from '@/components/RuleForm.vue'
import SuggestionWords from '@/components/SuggestionWords.vue'
import { useFormatting } from '@/lib/format'
import { suggestedRule, useRuleNames } from '@/lib/ruleSuggestions'
import { useSettling } from '@/lib/settling'

const props = defineProps<{ suggestion: RuleSuggestion }>()
const emit = defineEmits<{
  /** Whether to keep the card though its suggestion goes: its rule is being made. */
  hold: [on: boolean]
  /** It's settled, or left for later; `message` says how, if there's something to say. */
  done: [message: string]
}>()

const { names, failure: unnamed } = useRuleNames()
const formatting = useFormatting()
const dismissing = useDismissSuggestion()
const settling = useSettling()

const editing = ref(false)
const saved = ref<{ id: number; name: string }>()
const failure = ref('')
const heading = useTemplateRef<HTMLHeadingElement>('heading')
const waits = computed(() => settling.value || dismissing.isPending.value)

const suggested = computed(
  () =>
    names.value && {
      suggestion: props.suggestion,
      start: suggestedRule(props.suggestion, names.value),
    },
)

function accept() {
  if (waits.value || !suggested.value) return
  failure.value = ''
  editing.value = true
  emit('hold', true)
}

async function stopEditing() {
  editing.value = false
  emit('hold', false)
  await nextTick()
  heading.value?.focus()
}

async function dismiss() {
  if (waits.value) return
  failure.value = ''
  try {
    // Held, so the card is still here to say it's done once the suggestion has gone.
    emit('hold', true)
    await dismissing.mutateAsync(props.suggestion.id)
    emit('done', 'Suggestion dismissed.')
  } catch (error) {
    // Someone settled it already.
    if (error instanceof ApiError && error.status === 404) {
      emit('done', error.message)
      return
    }
    failure.value = error instanceof ApiError ? error.message : 'Something went wrong.'
    emit('hold', false)
  }
}
</script>

<template>
  <section
    aria-label="Make a rule"
    :class="
      // The form and the question after it have a frame of their own.
      !editing && 'flex flex-col gap-4 rounded-2xl border bg-card p-5 shadow-(--shadow-card)'
    "
  >
    <RuleForm
      v-if="editing && !saved && suggested"
      :suggested="suggested"
      :formatting="formatting"
      @saved="(id, name) => (saved = { id, name })"
      @cancel="stopEditing"
    />
    <ApplyToPast v-else-if="saved" :id="saved.id" :name="saved.name" @done="emit('done', $event)" />
    <template v-else>
      <h2 ref="heading" tabindex="-1" class="text-xl font-semibold outline-none">Make a rule?</h2>
      <SuggestionWords v-if="names" :suggestion="suggestion" :names="names" class="text-sm" />
      <p v-if="failure || unnamed" role="alert" class="text-sm text-destructive">
        {{ failure || unnamed }}
      </p>
      <div class="flex flex-wrap gap-2">
        <button
          type="button"
          class="min-h-row-touch rounded-md bg-primary px-4 py-2 font-medium text-primary-foreground"
          :class="{ 'opacity-50': dismissing.isPending.value }"
          :aria-disabled="waits || !names"
          @click="accept"
        >
          Accept
        </button>
        <button
          type="button"
          class="min-h-row-touch rounded-md border px-4 py-2 hover:bg-accent"
          :class="{ 'opacity-50': dismissing.isPending.value }"
          :aria-disabled="waits"
          @click="dismiss"
        >
          Dismiss
        </button>
        <button
          type="button"
          class="min-h-row-touch rounded-md border px-4 py-2 hover:bg-accent"
          :class="{ 'opacity-50': dismissing.isPending.value }"
          :aria-disabled="waits"
          @click="waits || emit('done', '')"
        >
          Later
        </button>
      </div>
    </template>
  </section>
</template>
