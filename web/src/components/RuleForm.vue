<script setup lang="ts">
// Adding a rule, changing `rule` (docs/spec/m3-categorization-review.md#rules--payees), or making
// one of a suggestion, filled in with what it proposes: its name, the conditions that must all
// match, and the actions it then takes. Saving is this form's; what comes after, like the past
// transactions, is its owner's.
import { X } from '@lucide/vue'
import { computed, nextTick, onMounted, ref, useTemplateRef } from 'vue'
import { useAccounts } from '@/api/accounts'
import { ApiError } from '@/api/client'
import { type Rule, type RuleContent, useSaveRule } from '@/api/rules'
import type { RuleSuggestion } from '@/api/ruleSuggestions'
import { usePayees, useTags } from '@/api/transactions'
import CategoryPicker from '@/components/CategoryPicker.vue'
import FormField from '@/components/FormField.vue'
import SearchSelect from '@/components/SearchSelect.vue'
import type { Formatting } from '@/lib/format'
import {
  ACTION_LABELS,
  blankRule,
  CONDITION_LABELS,
  newAction,
  newCondition,
  readRule,
  type RuleErrors,
  ruleFields,
} from '@/lib/ruleForm'

const props = defineProps<{
  /** The rule to change; none to add one. */
  rule?: Rule | undefined
  /** The suggestion to make a rule of, and the rule to start from. */
  suggested?: { suggestion: RuleSuggestion; start: RuleContent } | undefined
  formatting: Formatting
}>()
const emit = defineEmits<{ saved: [id: number, name: string]; cancel: [] }>()

const start = props.rule ?? props.suggested?.start
const fields = ref(start ? ruleFields(start, props.formatting) : blankRule())
const errors = ref<RuleErrors>({})
const failure = ref('')
const save = useSaveRule()

const payees = usePayees()
const payeeOptions = computed(() =>
  (payees.data.value ?? []).map(({ id, name }) => ({ value: String(id), label: name })),
)
const accounts = useAccounts()
const tags = useTags()

const title = computed(() =>
  props.rule ? `Edit ${props.rule.name}` : props.suggested ? 'Suggested rule' : 'New rule',
)
const form = useTemplateRef<HTMLFormElement>('form')
onMounted(() => {
  form.value?.scrollIntoView({ block: 'nearest' })
  form.value?.querySelector('input')?.focus()
})

/** Adds a line to `list`, or takes one away, keeping focus in the form. */
async function change(list: 'conditions' | 'actions', edit: () => void) {
  edit()
  await nextTick()
  const kinds = form.value?.querySelectorAll<HTMLSelectElement>(`[data-kind="${list}"]`)
  ;[...(kinds ?? [])].at(-1)?.focus()
}

async function submit() {
  failure.value = ''
  const read = readRule(fields.value, props.formatting)
  errors.value = 'errors' in read ? read.errors : {}
  if ('errors' in read) {
    failure.value = 'Check the rule.'
    return
  }
  try {
    const id = await save.mutateAsync({
      id: props.rule?.id,
      suggestion: props.suggested?.suggestion.id,
      rule: read.rule,
    })
    emit('saved', id, read.rule.name)
  } catch (error) {
    if (error instanceof ApiError && error.code === 'validation_failed') errors.value = error.fields
    failure.value = error instanceof ApiError ? error.message : 'Something went wrong.'
  }
}

const select = 'w-full min-w-0 rounded-md border bg-background px-3 py-2'
const line = 'flex flex-col gap-2 rounded-md border p-3'
const cross =
  'inline-flex min-h-row-touch min-w-row-touch shrink-0 items-center justify-center rounded-md text-muted-foreground hover:bg-accent disabled:opacity-50 lg:min-h-8 lg:min-w-8'
const adder = 'self-start rounded-md border px-3 py-1 text-sm disabled:opacity-50'
</script>

<template>
  <form
    ref="form"
    :aria-label="title"
    class="flex flex-col gap-4 rounded-xl border p-3"
    novalidate
    @submit.prevent="submit"
  >
    <h3 class="font-medium break-words">{{ title }}</h3>
    <FormField
      v-model="fields.name"
      name="rule-name"
      label="Name"
      autocomplete="off"
      :error="errors.name"
    />

    <fieldset
      class="flex min-w-0 flex-col gap-2"
      :aria-describedby="errors.conditions ? 'rule-conditions-error' : undefined"
    >
      <legend class="mb-1.5 text-sm font-medium">When a transaction matches all of these</legend>
      <div v-for="(condition, index) in fields.conditions" :key="condition.key" :class="line">
        <div class="flex items-center gap-2">
          <select
            v-model="condition.type"
            :aria-label="`Condition ${String(index + 1)}`"
            data-kind="conditions"
            :class="select"
            @change="Object.assign(condition, { value: '', to: '' })"
          >
            <option v-for="(label, type) in CONDITION_LABELS" :key="type" :value="type">
              {{ label }}
            </option>
          </select>
          <button
            type="button"
            :class="cross"
            :aria-label="`Remove condition ${String(index + 1)}`"
            :disabled="fields.conditions.length === 1"
            @click="change('conditions', () => fields.conditions.splice(index, 1))"
          >
            <X class="size-4" aria-hidden="true" />
          </button>
        </div>
        <SearchSelect
          v-if="condition.type === 'payee_is'"
          v-model="condition.value"
          :name="`rule-condition-${String(condition.key)}`"
          label="Payee"
          :options="payeeOptions"
        />
        <select
          v-else-if="condition.type === 'account_is'"
          v-model="condition.value"
          aria-label="Account"
          :class="select"
        >
          <option value="" disabled>Choose an account…</option>
          <option
            v-for="account in accounts.data.value?.accounts"
            :key="account.id"
            :value="String(account.id)"
          >
            {{ account.name }}
          </option>
        </select>
        <template v-else-if="condition.type === 'amount_is' || condition.type === 'amount_between'">
          <div class="flex gap-4 text-sm">
            <label class="inline-flex items-center gap-1.5">
              <input
                v-model="condition.direction"
                type="radio"
                :name="`rule-direction-${String(condition.key)}`"
                value="out"
              />
              Money out
            </label>
            <label class="inline-flex items-center gap-1.5">
              <input
                v-model="condition.direction"
                type="radio"
                :name="`rule-direction-${String(condition.key)}`"
                value="in"
              />
              Money in
            </label>
          </div>
          <div class="flex items-center gap-2">
            <input
              v-model="condition.value"
              :aria-label="condition.type === 'amount_is' ? 'Amount' : 'From'"
              inputmode="decimal"
              autocomplete="off"
              :class="select"
            />
            <template v-if="condition.type === 'amount_between'">
              <span aria-hidden="true" class="text-sm">to</span>
              <input
                v-model="condition.to"
                aria-label="To"
                inputmode="decimal"
                autocomplete="off"
                :class="select"
              />
            </template>
          </div>
        </template>
        <template v-else-if="condition.type !== 'money_in' && condition.type !== 'money_out'">
          <input
            v-model="condition.value"
            :aria-label="condition.type === 'description_matches' ? 'Pattern' : 'Text'"
            autocomplete="off"
            autocapitalize="off"
            spellcheck="false"
            :class="select"
          />
          <p v-if="condition.type === 'description_matches'" class="text-sm text-muted-foreground">
            A regular expression over the bank’s own text, like ^demo.*fuel. Upper and lower case
            are the same.
          </p>
        </template>
      </div>
      <p v-if="errors.conditions" id="rule-conditions-error" class="text-sm text-destructive">
        {{ errors.conditions }}
      </p>
      <button
        type="button"
        :class="adder"
        @click="change('conditions', () => fields.conditions.push(newCondition()))"
      >
        Add condition
      </button>
    </fieldset>

    <fieldset
      class="flex min-w-0 flex-col gap-2"
      :aria-describedby="errors.actions ? 'rule-actions-error' : undefined"
    >
      <legend class="mb-1.5 text-sm font-medium">Then</legend>
      <div v-for="(action, index) in fields.actions" :key="action.key" :class="line">
        <div class="flex items-center gap-2">
          <select
            v-model="action.type"
            :aria-label="`Action ${String(index + 1)}`"
            data-kind="actions"
            :class="select"
            @change="action.value = ''"
          >
            <option v-for="(label, type) in ACTION_LABELS" :key="type" :value="type">
              {{ label }}
            </option>
          </select>
          <button
            type="button"
            :class="cross"
            :aria-label="`Remove action ${String(index + 1)}`"
            :disabled="fields.actions.length === 1"
            @click="change('actions', () => fields.actions.splice(index, 1))"
          >
            <X class="size-4" aria-hidden="true" />
          </button>
        </div>
        <CategoryPicker
          v-if="action.type === 'set_category'"
          v-model="action.value"
          label="Category"
          placeholder="Choose a category…"
        />
        <SearchSelect
          v-else-if="action.type === 'rename_payee'"
          v-model="action.value"
          :name="`rule-action-${String(action.key)}`"
          label="New payee"
          :options="payeeOptions"
        />
        <select
          v-else-if="action.type === 'add_tag'"
          v-model="action.value"
          aria-label="Tag"
          :class="select"
        >
          <option value="" disabled>
            {{ tags.data.value?.length === 0 ? 'No tags yet' : 'Choose a tag…' }}
          </option>
          <option v-for="tag in tags.data.value" :key="tag.id" :value="String(tag.id)">
            #{{ tag.name }}
          </option>
        </select>
        <select
          v-else-if="action.type === 'mark_transfer_to'"
          v-model="action.value"
          aria-label="Other account"
          :class="select"
        >
          <option value="" disabled>Choose an account…</option>
          <option
            v-for="account in accounts.data.value?.accounts"
            :key="account.id"
            :value="String(account.id)"
          >
            {{ account.name }}
          </option>
        </select>
      </div>
      <p v-if="errors.actions" id="rule-actions-error" class="text-sm text-destructive">
        {{ errors.actions }}
      </p>
      <button
        type="button"
        :class="adder"
        @click="change('actions', () => fields.actions.push(newAction(fields.actions)))"
      >
        Add action
      </button>
    </fieldset>

    <p v-if="suggested?.suggestion.drops_always_review" class="text-sm text-muted-foreground">
      Saving also stops always reviewing the payee it was suggested for.
    </p>
    <p v-if="failure" role="alert" class="text-sm text-destructive">{{ failure }}</p>
    <div class="flex gap-2">
      <button
        type="submit"
        class="rounded-md bg-primary px-3 py-2 text-primary-foreground disabled:opacity-50"
        :disabled="save.isPending.value"
      >
        Save rule
      </button>
      <button
        type="button"
        class="rounded-md border px-3 py-2 disabled:opacity-50"
        :disabled="save.isPending.value"
        @click="emit('cancel')"
      >
        Cancel
      </button>
    </div>
  </form>
</template>
