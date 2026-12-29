<script setup lang="ts">
// One row of the Budget screen, in either view: what it's for, its tags and window, and its bar. A
// budget's name opens its edit form over the whole row, except a removed one's, which can't be
// changed. A row without a bar says what the slot holds.
import type { BudgetProgress } from '@/api/budgets'
import BudgetBar from '@/components/BudgetBar.vue'
import GroupMark from '@/components/GroupMark.vue'
import type { spentLink } from '@/lib/budgetScreen'

defineProps<{
  name: string
  /** Marks the name's button, to find it again. */
  budget?: number | undefined
  heading: 'h2' | 'h3'
  /** The group whose color marks the name. */
  mark?: number
  /** The group it's in, where the list doesn't show that. */
  under?: string
  hidden: boolean
  removed: boolean
  /** The budget's window, where it isn't the month shown. */
  window?: string | undefined
  progress?: BudgetProgress | undefined
  tick: boolean
  spentTo: ReturnType<typeof spentLink>
}>()
defineEmits<{ open: [] }>()

const rowButton =
  '-my-2 inline-flex min-h-11 min-w-0 items-center text-left break-words after:absolute after:inset-0 after:z-[1] lg:my-0 lg:min-h-0'
const tag = 'rounded border px-1 text-xs whitespace-nowrap text-muted-foreground'
</script>

<template>
  <div class="relative flex flex-col gap-1 p-3">
    <component
      :is="heading"
      class="flex flex-wrap items-center gap-x-1.5"
      :class="{ 'font-semibold': mark !== undefined && under === undefined }"
    >
      <GroupMark v-if="mark !== undefined" :group="mark" />
      <button
        v-if="progress && !removed"
        type="button"
        :class="rowButton"
        :data-budget="budget"
        @click="$emit('open')"
      >
        {{ name }}
      </button>
      <span v-else class="min-w-0 break-words">{{ name }}</span>
      <span v-if="hidden" :class="tag">Hidden</span>
      <span v-if="removed" :class="tag">Removed</span>
    </component>
    <p v-if="under" class="text-sm text-muted-foreground">{{ under }}</p>
    <p v-if="window" class="text-sm text-muted-foreground">{{ window }}</p>
    <BudgetBar v-if="progress" :name="name" :progress="progress" :tick="tick" :spent-to="spentTo" />
    <slot v-else />
  </div>
</template>
