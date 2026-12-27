<script setup lang="ts">
// What a suggested rule would do, in words (docs/spec/m3-categorization-review.md#rule-suggestions).
import type { RuleSuggestion } from '@/api/ruleSuggestions'
import { useFormatting } from '@/lib/format'
import { describeActions, describeConditions, type RuleNames } from '@/lib/rules'

defineProps<{ suggestion: RuleSuggestion; names: RuleNames }>()
const formatting = useFormatting()
</script>

<template>
  <div class="flex min-w-0 flex-col gap-1 break-words">
    <p>{{ describeConditions(suggestion.conditions, names, formatting) }}</p>
    <p>{{ describeActions(suggestion.actions, names) }}</p>
    <p v-if="suggestion.drops_always_review" class="text-muted-foreground">
      Accepting also stops always reviewing this payee, since rules skip payees set to Always
      review.
    </p>
  </div>
</template>
