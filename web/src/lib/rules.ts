// A rule in words, for Settings › Rules & payees (docs/spec/m3-categorization-review.md#4-rules).
import type { RuleAction, RuleCondition } from '@/api/rules'
import { type Formatting, formatMoney } from './format'

/** The names of what rules point at, by id. */
export interface RuleNames {
  payees: ReadonlyMap<number, string>
  accounts: ReadonlyMap<number, string>
  categories: ReadonlyMap<number, string>
  tags: ReadonlyMap<number, string>
}

/** `items`' names by id. */
export function namesById(
  items: readonly { id: number; name: string }[] = [],
): Map<number, string> {
  return new Map(items.map(({ id, name }) => [id, name]))
}

/** Every category's name by id, with its group's when another group has one of the same name. */
export function categoryNames(
  groups: readonly { name: string; categories: readonly { id: number; name: string }[] }[] = [],
): Map<number, string> {
  const all = groups.flatMap((group) =>
    group.categories.map(({ id, name }) => ({ id, name, group: group.name })),
  )
  const times = new Map<string, number>()
  for (const { name } of all) times.set(name, (times.get(name) ?? 0) + 1)
  return new Map(
    all.map(({ id, name, group }) => [
      id,
      (times.get(name) ?? 0) > 1 ? `${name} (${group})` : name,
    ]),
  )
}

type Money = Pick<Formatting, 'currency' | 'locale'>

function describeCondition(condition: RuleCondition, names: RuleNames, money: Money): string {
  const amount = (minor: number) => formatMoney(minor, money, { signed: true })
  switch (condition.type) {
    case 'payee_is':
      return `payee is ${names.payees.get(condition.payee_id) ?? 'unknown'}`
    case 'description_contains':
      return `description contains “${condition.text}”`
    case 'description_matches':
      return `description matches the pattern “${condition.pattern}”`
    case 'amount_is':
      return `amount is ${amount(condition.amount_minor)}`
    case 'amount_between': {
      const { from_minor, to_minor } = condition
      const [low, high] = [Math.min(from_minor, to_minor), Math.max(from_minor, to_minor)]
      return `amount is from ${amount(low)} to ${amount(high)}`
    }
    case 'money_in':
      return 'it’s money in'
    case 'money_out':
      return 'it’s money out'
    case 'account_is':
      return `account is ${names.accounts.get(condition.account_id) ?? 'unknown'}`
    case 'bank_category_is':
      return `bank category is “${condition.text}”`
    case 'bank_category_contains':
      return `bank category contains “${condition.text}”`
  }
}

function describeAction(action: RuleAction, names: RuleNames): string {
  switch (action.type) {
    case 'set_category':
      return `set category to ${names.categories.get(action.category_id) ?? 'unknown'}`
    case 'rename_payee':
      return `rename payee to ${names.payees.get(action.payee_id) ?? 'unknown'}`
    case 'send_to_review':
      return 'send to Review'
    case 'add_tag':
      return `add tag #${names.tags.get(action.tag_id) ?? 'unknown'}`
    // To the account for money out, from it for money in.
    case 'mark_transfer_to':
      return `mark as a transfer with ${names.accounts.get(action.account_id) ?? 'unknown'}`
  }
}

/** What a transaction must be, all of it: "If payee is Corner Market and it’s money out". */
export function describeConditions(
  conditions: readonly RuleCondition[],
  names: RuleNames,
  money: Money,
): string {
  return `If ${conditions.map((condition) => describeCondition(condition, names, money)).join(' and ')}`
}

/** What the rule then does: "Then set category to Groceries, add tag #weekly". */
export function describeActions(actions: readonly RuleAction[], names: RuleNames): string {
  return `Then ${actions.map((action) => describeAction(action, names)).join(', ')}`
}
