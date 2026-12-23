<script setup lang="ts">
// Review's searchable category picker (docs/spec/m3-categorization-review.md#review): the app's
// categories under their groups, narrowed by what's typed, hidden ones left out. The search has the
// focus from the start and the first match is highlighted; the arrows move on and Enter picks
// *(agent)*. Phone: a sheet, tall so the search stays above the on-screen keyboard *(agent)*;
// desktop: a dialog. It opens from the slot's button and closes on a pick.
import {
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogOverlay,
  DialogPortal,
  DialogRoot,
  DialogTitle,
  DialogTrigger,
  ListboxContent,
  ListboxFilter,
  ListboxGroup,
  ListboxGroupLabel,
  ListboxItem,
  ListboxRoot,
} from 'reka-ui'
import { computed, ref, useId, watch } from 'vue'
import { useCategories } from '@/api/categories'
import GroupMark from '@/components/GroupMark.vue'
import { searchCategories } from '@/lib/import'

const props = defineProps<{
  /** What the category is for, like the payee. */
  about: string
  /** The button does nothing: a pick now would be lost. */
  disabled?: boolean
}>()
const emit = defineEmits<{ pick: [categoryId: number] }>()

const categories = useCategories()
const open = ref(false)
const listId = useId()
const query = ref('')
const groups = computed(() => searchCategories(categories.data.value?.groups ?? [], query.value))

watch(open, (opened) => {
  if (opened) query.value = ''
})

function onOpen(wanted: boolean) {
  open.value = wanted && !props.disabled
}

function pick(categoryId: number) {
  open.value = false
  emit('pick', categoryId)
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
        class="fixed inset-x-0 bottom-0 z-50 flex h-[85dvh] flex-col gap-3 rounded-t-2xl border bg-background p-4 pb-[max(1rem,env(safe-area-inset-bottom))] lg:inset-auto lg:top-1/2 lg:left-1/2 lg:h-[70dvh] lg:w-full lg:max-w-md lg:-translate-x-1/2 lg:-translate-y-1/2 lg:rounded-2xl"
      >
        <div class="flex items-center justify-between gap-2">
          <DialogTitle class="font-semibold">Choose a category</DialogTitle>
          <DialogClose class="rounded-md px-2 py-1 text-sm hover:bg-accent">Cancel</DialogClose>
        </div>
        <DialogDescription class="truncate text-muted-foreground">{{ about }}</DialogDescription>
        <ListboxRoot highlight-on-hover class="flex min-h-0 flex-1 flex-col gap-3">
          <ListboxFilter
            v-model="query"
            auto-focus
            role="combobox"
            aria-expanded="true"
            aria-autocomplete="list"
            :aria-controls="listId"
            aria-label="Search categories"
            placeholder="Search categories"
            autocomplete="off"
            class="w-full rounded-md border bg-background px-3 py-2"
          />
          <p v-if="categories.isError.value" role="alert" class="text-destructive">
            {{ categories.error.value?.message }}
          </p>
          <p
            v-else-if="categories.isSuccess.value && groups.length === 0"
            role="status"
            class="px-2 text-muted-foreground"
          >
            Nothing matches.
          </p>
          <ListboxContent
            :id="listId"
            aria-label="Categories"
            class="min-h-0 flex-1 overflow-y-auto"
          >
            <ListboxGroup v-for="group in groups" :key="group.id" class="pb-2">
              <ListboxGroupLabel
                class="flex items-center gap-1.5 px-2 py-1 text-xs text-muted-foreground"
              >
                <GroupMark :group="group.id" />
                {{ group.name }}
              </ListboxGroupLabel>
              <ListboxItem
                v-for="category in group.categories"
                :key="category.id"
                :value="category.id"
                class="flex cursor-pointer items-center rounded px-2 py-1.5 data-[highlighted]:bg-accent"
                @select="pick(category.id)"
              >
                {{ category.name }}
              </ListboxItem>
            </ListboxGroup>
          </ListboxContent>
        </ListboxRoot>
      </DialogContent>
    </DialogPortal>
  </DialogRoot>
</template>
