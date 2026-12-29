<script setup lang="ts">
// The period picker every report uses (docs/spec/m4-budgets-reports.md#reports): a named period,
// or a custom first and last day. The report keeps the choice in its address.
import { type DayRange, isDay, type PeriodChoice, PERIODS, type PeriodId } from '@/lib/period'

const props = defineProps<{
  choice: PeriodChoice
  /** The days the choice covers, which Custom starts from. */
  days?: DayRange | undefined
}>()
const emit = defineEmits<{ change: [choice: PeriodChoice] }>()

function pick(event: Event) {
  const period = (event.target as HTMLSelectElement).value as PeriodId
  emit('change', period === 'custom' ? { period, ...props.days } : { period })
}

function set(end: 'from' | 'to', event: Event) {
  // A date input is empty while a day is half typed, and names years like 0002 while the year
  // is: the last whole day stays, and the field is left as typed.
  const day = (event.target as HTMLInputElement).value
  if (isDay(day)) emit('change', { ...props.choice, [end]: day })
}
</script>

<template>
  <div class="flex flex-wrap items-end gap-2">
    <select
      aria-label="Period"
      class="min-h-11 rounded-md border px-2"
      :value="choice.period"
      @change="pick"
    >
      <option v-for="period in PERIODS" :key="period.id" :value="period.id">
        {{ period.label }}
      </option>
    </select>
    <template v-if="choice.period === 'custom'">
      <label class="flex flex-col text-xs text-muted-foreground">
        From
        <input
          type="date"
          max="9999-12-31"
          class="min-h-11 rounded-md border px-2 text-base text-foreground"
          :value="choice.from"
          @change="set('from', $event)"
        />
      </label>
      <label class="flex flex-col text-xs text-muted-foreground">
        To
        <input
          type="date"
          max="9999-12-31"
          class="min-h-11 rounded-md border px-2 text-base text-foreground"
          :value="choice.to"
          @change="set('to', $event)"
        />
      </label>
    </template>
  </div>
</template>
