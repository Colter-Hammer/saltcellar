<script setup lang="ts">
// How many wait behind a navigation item, like Review's: nothing while there are none. Past 99 it
// reads "99+"; a screen reader hears the real number *(agent)*.
defineProps<{ count: number }>()
</script>

<template>
  <span
    v-if="count > 0"
    class="rounded-full bg-primary px-1.5 text-xs font-medium text-primary-foreground tabular-nums"
  >
    <span aria-hidden="true">{{ count > 99 ? '99+' : count }}</span>
    <span class="sr-only">{{ count }} waiting</span>
  </span>
</template>
