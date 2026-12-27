<script setup lang="ts">
// The import's Done step: what the history re-check found
// (docs/spec/m3-categorization-review.md#history-re-check). Review fixes opens the screen; Later
// puts the buttons away and says where to find it *(agent)*.
import { nextTick, ref } from 'vue'
import { RouterLink } from 'vue-router'

defineProps<{ words: string }>()

const later = ref(false)
const line = ref<HTMLElement>()

/** The pressed button goes, so the focus moves to the line, which now says where to look. */
async function putOff() {
  later.value = true
  await nextTick()
  line.value?.focus()
}
</script>

<template>
  <div class="flex flex-wrap items-center justify-between gap-3 rounded-xl border p-4">
    <p ref="line" tabindex="-1" class="outline-none">
      {{ words }}<template v-if="later">. Re-check history has them when you’re ready.</template>
    </p>
    <div v-if="!later" class="flex flex-wrap gap-2">
      <RouterLink
        to="/history-recheck"
        class="inline-flex min-h-row-touch items-center rounded-md border px-3 py-2 hover:bg-accent"
      >
        Review fixes
      </RouterLink>
      <button
        type="button"
        class="min-h-row-touch rounded-md border px-3 py-2 hover:bg-accent"
        @click="putOff"
      >
        Later
      </button>
    </div>
  </div>
</template>
