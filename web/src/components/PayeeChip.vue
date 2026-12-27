<script setup lang="ts">
// The payee Transactions is narrowed to, by a link from elsewhere, and a way out of it. It isn't a
// list to pick from like the other chips: there are too many payees, and the search finds them
// *(agent)*.
import { X } from '@lucide/vue'
import { computed } from 'vue'
import { usePayees } from '@/api/transactions'

const props = defineProps<{ payee: string }>()
const emit = defineEmits<{ remove: [] }>()

const payees = usePayees()
const name = computed(
  () => payees.data.value?.find(({ id }) => String(id) === props.payee)?.name ?? 'One payee',
)
</script>

<template>
  <button
    type="button"
    :aria-label="`Remove payee filter: ${name}`"
    class="inline-flex max-w-full items-center gap-1 rounded-full border border-primary bg-primary/10 px-3 py-1 font-medium"
    @click="emit('remove')"
  >
    <span class="truncate">{{ name }}</span>
    <X class="size-4 shrink-0" aria-hidden="true" />
  </button>
</template>
