<script setup lang="ts">
// The rules on Settings › Rules & payees (docs/spec/m3-categorization-review.md#rules--payees), in
// the order they're tried: each in words, turned on or off as soon as it's picked, and deleted
// after asking, since that can't be undone.
import { computed, nextTick, ref, useTemplateRef } from 'vue'
import { useAccounts } from '@/api/accounts'
import { useCategories } from '@/api/categories'
import { type Rule, useDeleteRule, useRules, useSetRuleEnabled } from '@/api/rules'
import { usePayees, useTags } from '@/api/transactions'
import { useFormatting } from '@/lib/format'
import {
  categoryNames,
  describeActions,
  describeConditions,
  namesById,
  type RuleNames,
} from '@/lib/rules'

const rules = useRules()
const payees = usePayees()
const accounts = useAccounts()
const categories = useCategories()
const tags = useTags()
const setEnabled = useSetRuleEnabled()
const remove = useDeleteRule()
const formatting = useFormatting()

// Kept here, since the mutation tells only of its latest change.
const unsaved = ref('')
const queries = [rules, payees, accounts, categories, tags]
// The rules wait for the names in them.
const loaded = computed(() => queries.every((query) => query.data.value !== undefined))
const failure = computed(
  () => queries.find((query) => query.isError.value)?.error.value?.message ?? unsaved.value,
)
const names = computed<RuleNames>(() => ({
  payees: namesById(payees.data.value),
  accounts: namesById(accounts.data.value?.accounts),
  categories: categoryNames(categories.data.value?.groups),
  tags: namesById(tags.data.value),
}))

/** The rule whose deletion is being asked about. */
const asking = ref<number>()
const deleted = ref('')
const status = useTemplateRef<HTMLParagraphElement>('status')
const list = useTemplateRef<HTMLUListElement>('list')

async function toggle({ id, name }: Rule, event: Event) {
  unsaved.value = ''
  try {
    await setEnabled.mutateAsync({ id, enabled: (event.target as HTMLInputElement).checked })
  } catch (error) {
    unsaved.value = `${name} wasn't changed. ${error instanceof Error ? error.message : ''}`
  }
}

/** Moves focus to the part of the list `selector` finds. */
async function focusOn(selector: string) {
  await nextTick()
  list.value?.querySelector<HTMLElement>(selector)?.focus()
}

function ask(id: number) {
  remove.reset()
  asking.value = id
  return focusOn('[role="alertdialog"]')
}

function cancel(id: number) {
  asking.value = undefined
  return focusOn(`[data-delete="${String(id)}"]`)
}

async function confirm({ id, name }: Rule) {
  deleted.value = ''
  try {
    await remove.mutateAsync(id)
    deleted.value = `Deleted ${name}.`
  } catch {
    // Shown beside the question, unless the reload found the rule gone already.
    if (rules.data.value?.some((rule) => rule.id === id)) return
    deleted.value = `${name} was already deleted.`
  }
  asking.value = undefined
  await nextTick()
  status.value?.focus()
}
</script>

<template>
  <section aria-labelledby="rules-heading" class="flex flex-col gap-3">
    <h2 id="rules-heading" class="text-lg font-semibold">Rules</h2>
    <p class="text-sm text-muted-foreground">
      The first rule here that's on and matches a new transaction applies. Payees set to Always
      review skip the rules. Changing or deleting a rule leaves what it already did.
    </p>
    <p v-if="failure" role="alert" class="text-sm text-destructive">{{ failure }}</p>
    <!-- Always here, so a screen reader hears what arrives in it. -->
    <p ref="status" role="status" tabindex="-1" class="text-sm" :class="{ 'sr-only': !deleted }">
      {{ deleted }}
    </p>

    <template v-if="loaded">
      <p v-if="rules.data.value?.length === 0" class="text-sm text-muted-foreground">
        No rules yet.
      </p>
      <ul v-else ref="list" aria-label="Rules" class="divide-y rounded-xl border">
        <li v-for="rule in rules.data.value" :key="rule.id" class="flex flex-col gap-2 p-3">
          <div class="flex items-start gap-3">
            <div class="flex min-w-0 flex-1 flex-col gap-1 break-words">
              <h3 class="font-medium" :class="{ 'text-muted-foreground': !rule.enabled }">
                {{ rule.name }}
              </h3>
              <p class="text-sm text-muted-foreground">
                {{ describeConditions(rule.conditions, names, formatting) }}
              </p>
              <p class="text-sm text-muted-foreground">
                {{ describeActions(rule.actions, names) }}
              </p>
            </div>
            <div class="flex shrink-0 flex-col items-end gap-1">
              <label class="flex min-h-row-touch items-center gap-2 text-sm lg:min-h-8">
                <input
                  type="checkbox"
                  class="size-4"
                  :aria-label="`Enabled: ${rule.name}`"
                  :checked="rule.enabled"
                  @change="toggle(rule, $event)"
                />
                Enabled
              </label>
              <button
                type="button"
                class="rounded-md border px-3 py-1 text-sm text-destructive"
                :data-delete="rule.id"
                :aria-label="`Delete ${rule.name}`"
                @click="ask(rule.id)"
              >
                Delete
              </button>
            </div>
          </div>
          <div
            v-if="asking === rule.id"
            role="alertdialog"
            tabindex="-1"
            :aria-labelledby="`delete-rule-${String(rule.id)}`"
            class="flex flex-col gap-2 rounded-md border border-destructive p-3 text-sm"
          >
            <p :id="`delete-rule-${String(rule.id)}`" class="break-words">
              Delete {{ rule.name }}? This can't be undone.
            </p>
            <p v-if="remove.isError.value" role="alert" class="text-destructive">
              {{ remove.error.value?.message }}
            </p>
            <div class="flex flex-wrap gap-2">
              <button
                type="button"
                class="rounded-md border px-3 py-1 text-destructive"
                :disabled="remove.isPending.value"
                @click="confirm(rule)"
              >
                Delete
              </button>
              <button type="button" class="rounded-md border px-3 py-1" @click="cancel(rule.id)">
                Cancel
              </button>
            </div>
          </div>
        </li>
      </ul>
    </template>
  </section>
</template>
