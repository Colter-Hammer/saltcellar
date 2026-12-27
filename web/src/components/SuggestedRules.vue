<script setup lang="ts">
// The rules the app proposes, first on Settings › Rules & payees
// (docs/spec/m3-categorization-review.md#rules--payees). Accept is its owner's, which opens the
// rule's form; Dismiss is done here.
import { nextTick, ref, useTemplateRef } from 'vue'
import { ApiError } from '@/api/client'
import {
  type RuleSuggestion,
  useDismissSuggestion,
  useRuleSuggestions,
} from '@/api/ruleSuggestions'
import SuggestionWords from '@/components/SuggestionWords.vue'
import type { RuleNames } from '@/lib/rules'

defineProps<{
  /** None until they've loaded: the suggestions wait for them. */
  names: RuleNames | undefined
  /** A rule is being edited or applied. */
  disabled: boolean
}>()
const emit = defineEmits<{ accept: [suggestion: RuleSuggestion] }>()

const suggestions = useRuleSuggestions()
const dismissing = useDismissSuggestion()
const said = ref('')
const failure = ref('')
const status = useTemplateRef<HTMLParagraphElement>('status')
const list = useTemplateRef<HTMLUListElement>('list')

function accept(suggestion: RuleSuggestion) {
  said.value = ''
  failure.value = ''
  emit('accept', suggestion)
}

async function dismiss(id: number) {
  said.value = ''
  failure.value = ''
  try {
    await dismissing.mutateAsync(id)
    said.value = 'Suggestion dismissed.'
  } catch (error) {
    failure.value = error instanceof ApiError ? error.message : 'Something went wrong.'
    return
  }
  await nextTick()
  status.value?.focus()
}

defineExpose({
  /** Moves focus to suggestion `id`'s Accept; false if it isn't waiting anymore. */
  focus(id: number): boolean {
    const button = list.value?.querySelector<HTMLElement>(`[data-accept="${String(id)}"]`)
    button?.focus()
    return button != null
  },
})
</script>

<template>
  <section aria-labelledby="suggested-rules-heading" class="flex flex-col gap-3">
    <h2 id="suggested-rules-heading" class="text-lg font-semibold">Suggested rules</h2>
    <p v-if="suggestions.isError.value" role="alert" class="text-sm text-destructive">
      {{ suggestions.error.value?.message }}
    </p>
    <p v-if="failure" role="alert" class="text-sm text-destructive">{{ failure }}</p>
    <!-- Always here, so a screen reader hears what arrives in it. -->
    <p ref="status" role="status" tabindex="-1" class="text-sm" :class="{ 'sr-only': !said }">
      {{ said }}
    </p>
    <p v-if="suggestions.data.value?.length === 0" class="text-sm text-muted-foreground">
      No suggestions yet.
    </p>
    <ul
      v-else-if="suggestions.data.value && names"
      ref="list"
      aria-label="Suggested rules"
      class="divide-y rounded-xl border"
    >
      <li
        v-for="suggestion in suggestions.data.value"
        :key="suggestion.id"
        class="flex flex-col gap-2 p-3 text-sm"
      >
        <SuggestionWords :id="`suggestion-${String(suggestion.id)}`" :suggestion :names />
        <div class="flex gap-2">
          <button
            type="button"
            class="min-h-row-touch rounded-md bg-primary px-3 py-1 font-medium text-primary-foreground disabled:opacity-50 lg:min-h-0"
            :data-accept="suggestion.id"
            :aria-describedby="`suggestion-${String(suggestion.id)}`"
            :disabled="disabled || dismissing.isPending.value"
            @click="accept(suggestion)"
          >
            Accept
          </button>
          <button
            type="button"
            class="min-h-row-touch rounded-md border px-3 py-1 disabled:opacity-50 lg:min-h-0"
            :aria-describedby="`suggestion-${String(suggestion.id)}`"
            :disabled="disabled || dismissing.isPending.value"
            @click="dismiss(suggestion.id)"
          >
            Dismiss
          </button>
        </div>
      </li>
    </ul>
  </section>
</template>
