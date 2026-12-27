<script setup lang="ts">
// The suggested rules, then the rules, on Settings › Rules & payees
// (docs/spec/m3-categorization-review.md#rules--payees). The rules show in the order they're tried:
// each in words, turned on or off as soon as it's picked, changed in a form above the list, and
// deleted after asking, since that can't be undone. Accepting a suggestion opens the same form,
// filled in. A rule just saved is offered for the past transactions it would change.
import { computed, nextTick, ref, useTemplateRef } from 'vue'
import {
  type Rule,
  type RuleContent,
  useDeleteRule,
  useRules,
  useSetRuleEnabled,
} from '@/api/rules'
import type { RuleSuggestion } from '@/api/ruleSuggestions'
import ApplyToPast from '@/components/ApplyToPast.vue'
import RuleForm from '@/components/RuleForm.vue'
import SuggestedRules from '@/components/SuggestedRules.vue'
import { useFormatting } from '@/lib/format'
import { describeActions, describeConditions } from '@/lib/rules'
import { suggestedRule, useRuleNames } from '@/lib/ruleSuggestions'

const rules = useRules()
const { names, failure: unnamed } = useRuleNames()
const setEnabled = useSetRuleEnabled()
const remove = useDeleteRule()
const formatting = useFormatting()

// Kept here, since the mutation tells only of its latest change.
const unsaved = ref('')
// The rules wait for the names in them.
const loaded = computed(() => rules.data.value !== undefined && names.value !== undefined)
const failure = computed(() => rules.error.value?.message ?? (unnamed.value || unsaved.value))

/** The rule whose deletion is being asked about. */
const asking = ref<number>()
/** What was just done, said in the status line. */
const said = ref('')
const status = useTemplateRef<HTMLParagraphElement>('status')
const list = useTemplateRef<HTMLUListElement>('list')
const adder = useTemplateRef<HTMLButtonElement>('adder')
const suggestions = useTemplateRef<InstanceType<typeof SuggestedRules>>('suggestions')

/** The form that's open: for a rule as it was when opened, for a suggestion, or for a new one. */
const editing = ref<{
  rule?: Rule
  suggested?: { suggestion: RuleSuggestion; start: RuleContent }
}>()
/** The rule just saved, to offer for past transactions; `turn` tells one save from the next. */
const justSaved = ref<{ turn: number; id: number; name: string }>()
const applying = ref(false)
let turn = 0

/** Puts away what the last save or delete left on the screen. */
function clear() {
  justSaved.value = undefined
  said.value = ''
}

function edit(rule?: Rule) {
  clear()
  asking.value = undefined
  editing.value = rule ? { rule } : {}
}

function accept(suggestion: RuleSuggestion) {
  if (!names.value) return
  edit()
  editing.value = { suggested: { suggestion, start: suggestedRule(suggestion, names.value) } }
}

async function stopEditing() {
  const id = editing.value?.rule?.id
  const suggestion = editing.value?.suggested?.suggestion.id
  editing.value = undefined
  await nextTick()
  if (suggestion !== undefined && suggestions.value?.focus(suggestion)) return
  const opener = list.value?.querySelector<HTMLElement>(`[data-edit="${String(id)}"]`)
  ;(opener ?? adder.value)?.focus()
}

/** Says `message`, and moves focus there. */
async function say(message: string) {
  said.value = message
  await nextTick()
  status.value?.focus()
}

async function saved(id: number, name: string) {
  editing.value = undefined
  clear()
  const off = rules.data.value?.some((rule) => rule.id === id && !rule.enabled)
  if (off) {
    await say(`Saved ${name}. It’s off, so it applies to nothing until it’s turned on.`)
    return
  }
  justSaved.value = { turn: (turn += 1), id, name }
}

/** What came of offering it. */
function settled(message: string) {
  justSaved.value = undefined
  return say(message)
}

async function toggle({ id, name }: Rule, event: Event) {
  unsaved.value = ''
  // What it would change depends on which rules are on.
  clear()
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
  clear()
  remove.reset()
  asking.value = id
  return focusOn('[role="alertdialog"]')
}

function cancel(id: number) {
  asking.value = undefined
  return focusOn(`[data-delete="${String(id)}"]`)
}

async function confirm({ id, name }: Rule) {
  clear()
  try {
    await remove.mutateAsync(id)
    said.value = `Deleted ${name}.`
  } catch {
    // Shown beside the question, unless the reload found the rule gone already.
    if (rules.data.value?.some((rule) => rule.id === id)) return
    said.value = `${name} was already deleted.`
  }
  asking.value = undefined
  if (editing.value?.rule?.id === id) editing.value = undefined
  await nextTick()
  status.value?.focus()
}
</script>

<template>
  <SuggestedRules
    ref="suggestions"
    :names="names"
    :disabled="editing !== undefined || applying"
    @accept="accept"
  />
  <section aria-labelledby="rules-heading" class="flex flex-col gap-3">
    <div class="flex items-center justify-between gap-3">
      <h2 id="rules-heading" class="text-lg font-semibold">Rules</h2>
      <button
        v-if="loaded && !editing"
        ref="adder"
        type="button"
        class="rounded-md border px-3 py-1 text-sm font-medium disabled:opacity-50"
        :disabled="applying"
        @click="edit()"
      >
        New rule
      </button>
    </div>
    <p class="text-sm text-muted-foreground">
      The first rule here that's on and matches a new transaction applies. Payees set to Always
      review skip the rules. Changing or deleting a rule leaves what it already did.
    </p>
    <p v-if="failure" role="alert" class="text-sm text-destructive">{{ failure }}</p>
    <!-- Always here, so a screen reader hears what arrives in it. -->
    <p ref="status" role="status" tabindex="-1" class="text-sm" :class="{ 'sr-only': !said }">
      {{ said }}
    </p>

    <ApplyToPast
      v-if="justSaved"
      :id="justSaved.id"
      :key="justSaved.turn"
      v-model:busy="applying"
      :name="justSaved.name"
      @done="settled"
    />

    <template v-if="names && loaded">
      <RuleForm
        v-if="editing"
        :key="editing.rule?.id ?? 'new'"
        :rule="editing.rule"
        :suggested="editing.suggested"
        :formatting="formatting"
        @saved="saved"
        @cancel="stopEditing"
      />
      <p v-if="rules.data.value?.length === 0 && !editing" class="text-sm text-muted-foreground">
        No rules yet.
      </p>
      <ul
        v-else-if="rules.data.value?.length"
        ref="list"
        aria-label="Rules"
        class="divide-y rounded-xl border"
      >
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
                  :disabled="applying"
                  @change="toggle(rule, $event)"
                />
                Enabled
              </label>
              <div class="flex gap-2">
                <button
                  type="button"
                  class="rounded-md border px-3 py-1 text-sm disabled:opacity-50"
                  :data-edit="rule.id"
                  :aria-label="`Edit ${rule.name}`"
                  :disabled="editing !== undefined || applying"
                  @click="edit(rule)"
                >
                  Edit
                </button>
                <button
                  type="button"
                  class="rounded-md border px-3 py-1 text-sm text-destructive disabled:opacity-50"
                  :data-delete="rule.id"
                  :aria-label="`Delete ${rule.name}`"
                  :disabled="applying"
                  @click="ask(rule.id)"
                >
                  Delete
                </button>
              </div>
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
                :disabled="remove.isPending.value || applying"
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
