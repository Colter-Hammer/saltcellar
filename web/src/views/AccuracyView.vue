<script setup lang="ts">
// Categorizer accuracy (docs/spec/m3-categorization-review.md#accuracy): how many of the categories
// the app gave were changed, how often its first suggestion was picked, and the months so far.
import { ChartLine, TriangleAlert } from '@lucide/vue'
import { computed } from 'vue'
import { useAccuracy } from '@/api/accuracy'
import AccuracyChart from '@/components/AccuracyChart.vue'
import { formatShare } from '@/lib/accuracy'
import { useFormatting } from '@/lib/format'

const accuracy = useAccuracy()
const formatting = useFormatting()
const share = (part: number, whole: number) => formatShare(part, whole, formatting.value.locale)

const groups = computed(() => {
  const found = accuracy.data.value
  if (!found) return []
  const changed = (name: string, { applied, changed }: { applied: number; changed: number }) => ({
    name,
    part: changed,
    whole: applied,
  })
  const picked = (name: string, { shown, picked }: { shown: number; picked: number }) => ({
    name,
    part: picked,
    whole: shown,
  })
  return [
    {
      title: 'Changed afterwards',
      none: 'None categorized',
      rows: [
        changed('By rules', found.recent_rule),
        changed('By payee history', found.recent_history),
      ],
    },
    {
      title: 'First suggestion picked in Review',
      none: 'None shown',
      rows: [
        picked('From payee history', found.history_suggestions),
        picked('From the classifier', found.classifier_suggestions),
      ],
    },
  ]
})
</script>

<template>
  <div class="flex flex-col gap-4 p-4 lg:max-w-2xl lg:px-6">
    <p v-if="accuracy.error.value" role="alert" class="text-destructive">
      {{ accuracy.error.value.message }}
    </p>
    <template v-else-if="accuracy.data.value">
      <h2 class="text-sm text-muted-foreground">Last 90 days</h2>
      <div
        v-if="accuracy.data.value.warning"
        role="status"
        class="flex gap-3 rounded-xl border border-near-limit p-4"
      >
        <TriangleAlert class="mt-0.5 size-5 shrink-0 text-near-limit" aria-hidden="true" />
        <p>
          More than 2% of what the app categorized was changed afterwards. A wrong rule or a payee
          with mixed spending is the usual cause: see
          <RouterLink to="/settings/rules" class="underline">Rules &amp; payees</RouterLink>.
        </p>
      </div>
      <dl class="grid grid-cols-2 gap-4">
        <div class="flex flex-col rounded-xl border bg-card p-4 shadow-(--shadow-card)">
          <dt class="text-xs text-muted-foreground">Categorized by the app</dt>
          <dd class="text-3xl font-semibold tabular-nums">
            {{ accuracy.data.value.recent.applied }}
          </dd>
        </div>
        <div class="flex flex-col rounded-xl border bg-card p-4 shadow-(--shadow-card)">
          <dt class="text-xs text-muted-foreground">Changed afterwards</dt>
          <dd class="text-3xl font-semibold tabular-nums">
            {{ share(accuracy.data.value.recent.changed, accuracy.data.value.recent.applied) }}
          </dd>
        </div>
      </dl>
      <section
        v-for="group in groups"
        :key="group.title"
        :aria-label="group.title"
        class="rounded-xl border bg-card p-4 shadow-(--shadow-card)"
      >
        <h3 class="font-medium">{{ group.title }}</h3>
        <dl class="mt-2 divide-y">
          <div v-for="row in group.rows" :key="row.name" class="flex items-baseline gap-3 py-2">
            <dt class="flex-1">{{ row.name }}</dt>
            <dd v-if="row.whole === 0" class="text-sm text-muted-foreground">{{ group.none }}</dd>
            <dd v-else class="tabular-nums">
              <span class="font-medium">{{ share(row.part, row.whole) }}</span>
              <span class="text-sm text-muted-foreground">
                ({{ row.part }} of {{ row.whole }})</span
              >
            </dd>
          </div>
        </dl>
      </section>
      <section aria-labelledby="by-month" class="flex flex-col gap-2">
        <h2 id="by-month" class="font-medium">Accuracy by month</h2>
        <p class="text-sm text-muted-foreground">
          The share of what the app categorized that nobody changed.
        </p>
        <AccuracyChart
          v-if="accuracy.data.value.months.length > 0"
          :months="accuracy.data.value.months"
        />
        <div v-else class="flex flex-col items-center gap-2 py-12 text-muted-foreground">
          <ChartLine class="size-8" aria-hidden="true" />
          <p class="text-center">The app hasn’t categorized anything on its own yet.</p>
        </div>
      </section>
    </template>
    <p v-else class="text-sm text-muted-foreground">Counting…</p>
  </div>
</template>
