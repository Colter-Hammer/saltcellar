// The rules the app proposes (docs/spec/m3-categorization-review.md#rule-suggestions): which one a
// **Make a rule?** card offers, and the rule it starts from.
import { computed, ref, shallowRef, watch } from 'vue'
import { useAccounts } from '@/api/accounts'
import { useCategories } from '@/api/categories'
import type { RuleContent } from '@/api/rules'
import {
  type RuleSuggestion,
  useLoadedSuggestions,
  useRuleSuggestions,
} from '@/api/ruleSuggestions'
import { usePayees, useTags } from '@/api/transactions'
import { categoryNames, namesById, type RuleNames } from './rules'

/** What rules point at, by name. `names` waits for all of them; `failure` says why one won't come. */
export function useRuleNames() {
  const payees = usePayees()
  const accounts = useAccounts()
  const categories = useCategories()
  const tags = useTags()
  const queries = [payees, accounts, categories, tags]
  const names = computed<RuleNames | undefined>(() =>
    queries.some((query) => query.data.value === undefined)
      ? undefined
      : {
          payees: namesById(payees.data.value),
          accounts: namesById(accounts.data.value?.accounts),
          categories: categoryNames(categories.data.value?.groups),
          tags: namesById(tags.data.value),
        },
  )
  const failure = computed(
    () => queries.find((query) => query.isError.value)?.error.value?.message ?? '',
  )
  return { names, failure }
}

/** The longest name a rule can have (`domain::categories::Name`). */
const LONGEST_NAME = 64

/** The rule the editor starts from, named after its payee and category *(agent)*. */
export function suggestedRule(
  { payee_id, conditions, actions }: RuleSuggestion,
  names: RuleNames,
): RuleContent {
  const payee = payee_id === null ? undefined : names.payees.get(payee_id)
  const categories = actions.map((action) =>
    action.type === 'set_category' ? names.categories.get(action.category_id) : undefined,
  )
  const letters = Array.from([payee, ...categories].filter((name) => name !== undefined).join(': '))
  const name =
    letters.length > LONGEST_NAME
      ? `${letters.slice(0, LONGEST_NAME - 1).join('')}…`
      : letters.join('')
  return { name, conditions, actions }
}

/**
 * The suggestions an action on this screen brought for payee `payeeId`, offered one at a time. Only
 * `current` is to be shown: it goes by itself when its suggestion does, unless it's held, as while
 * its rule is edited and once that's saved.
 */
export function useOffered(payeeId: () => number | null | undefined) {
  const { data } = useRuleSuggestions()
  const loaded = useLoadedSuggestions()
  // A query tells its components of a reload a moment after the action that awaited it goes on, so
  // the action's end reads what was loaded itself.
  const waiting = shallowRef(loaded())
  watch(data, () => (waiting.value = loaded()), { flush: 'sync' })
  const ids = () => new Set(waiting.value?.map(({ id }) => id))
  /** The ones that aren't news. */
  let known = ids()
  const offered = ref(new Set<number>())
  const held = ref<RuleSuggestion>()
  const current = computed(
    () =>
      held.value ??
      waiting.value?.find(({ id, payee_id }) => offered.value.has(id) && payee_id === payeeId()),
  )
  /** Takes what waits now as known, so only later ones are offered. */
  function catchUp() {
    waiting.value = loaded()
    known = ids()
  }
  return {
    /** Every suggestion waiting, whatever brought it. */
    waiting,
    current,
    held: computed(() => held.value !== undefined),
    catchUp,
    /** Offers those that came since the last `catchUp` or `offerNew`. */
    offerNew() {
      const before = known
      catchUp()
      for (const id of known) if (!before.has(id)) offered.value.add(id)
    },
    /** Keeps `current` on the screen, or lets it go with its suggestion again. */
    hold(on: boolean) {
      held.value = on ? current.value : undefined
    },
    /** `current` is settled, or left for later. What settling it brought waits in the list. */
    next() {
      if (current.value) offered.value.delete(current.value.id)
      held.value = undefined
      catchUp()
    },
    /** Offers nothing, until something new comes. */
    clear() {
      offered.value.clear()
      held.value = undefined
      catchUp()
    },
  }
}
