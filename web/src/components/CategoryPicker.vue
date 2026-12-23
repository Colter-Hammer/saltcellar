<script setup lang="ts">
// Pick one of the app's categories, grouped as Settings › Categories has them; hidden ones aren't
// offered. Shared: From Actual, undecided uses it now, Review in milestone 3 will too *(agent)*.
// The value is the category's id as text, or empty while none is picked. A native list can't draw
// icons, so the picked category's group dot and icon sit beside it *(agent)*.
import { computed } from 'vue'
import { useCategories } from '@/api/categories'
import GroupMark from '@/components/GroupMark.vue'
import { offeredCategories } from '@/lib/import'

defineProps<{
  /** The picker's accessible name. */
  label: string
  /** The empty first option's words, like "Move all to…". */
  placeholder: string
}>()
const value = defineModel<string>({ required: true })

const categories = useCategories()
const groups = computed(() => offeredCategories(categories.data.value?.groups ?? []))
// A row can already be in a hidden category: it still shows as the pick, though it isn't offered.
const hidden = computed(() => {
  const picked = (list: { id: number }[]) => list.find(({ id }) => String(id) === value.value)
  if (groups.value.some((group) => picked(group.categories))) return undefined
  const all = (categories.data.value?.groups ?? []).flatMap((group) => group.categories)
  return all.find(({ id }) => String(id) === value.value)
})
</script>

<template>
  <span class="flex w-full max-w-64 items-center gap-1.5">
    <GroupMark v-if="value !== ''" :category="Number(value)" />
    <select
      v-model="value"
      :aria-label="label"
      class="w-full min-w-0 rounded-md border bg-background px-2 py-1"
    >
      <option value="">{{ placeholder }}</option>
      <option v-if="hidden" :value="value">{{ hidden.name }} (hidden)</option>
      <optgroup v-for="group in groups" :key="group.id" :label="group.name">
        <option
          v-for="category in group.categories"
          :key="category.id"
          :value="String(category.id)"
        >
          {{ category.name }}
        </option>
      </optgroup>
    </select>
  </span>
</template>
