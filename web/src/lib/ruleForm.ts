// The rule editor (docs/spec/m3-categorization-review.md#rules--payees): a rule's conditions and
// actions as the form edits them, read from a rule and into what the API takes. Nothing here talks
// to the server, which checks the whole rule again (`domain::rules`).
import type { RuleAction, RuleCondition, RuleContent } from '@/api/rules'
import { type Formatting, formatMoney, parseMoney } from '@/lib/format'
import { amountText } from '@/lib/manual'
import { inDirection } from '@/lib/split'

/** A condition as edited. Ids are text, empty while none is chosen. */
export interface ConditionFields {
  /** Tells the form's lines apart. */
  key: number
  type: RuleCondition['type']
  /** The payee, the account, the text, the pattern, or the amount as typed. */
  value: string
  /** The other end of **amount is between**. */
  to: string
  /** The amounts' direction; one that goes the other way is typed with a minus *(agent)*. */
  direction: 'out' | 'in'
}

/** An action as edited; `value` is the id of the category, payee, tag or account. */
export interface ActionFields {
  key: number
  type: RuleAction['type']
  value: string
}

export interface RuleFields {
  name: string
  conditions: ConditionFields[]
  actions: ActionFields[]
}

export type RuleErrors = Partial<Record<keyof RuleContent, string>>

type Money = Pick<Formatting, 'currency' | 'locale'>

export const CONDITION_LABELS: Readonly<Record<RuleCondition['type'], string>> = {
  payee_is: 'Payee is',
  description_contains: 'Description contains',
  description_matches: 'Description matches a pattern',
  amount_is: 'Amount is',
  amount_between: 'Amount is between',
  money_in: 'It’s money in',
  money_out: 'It’s money out',
  account_is: 'Account is',
  bank_category_is: 'Bank category is',
  bank_category_contains: 'Bank category contains',
}

export const ACTION_LABELS: Readonly<Record<RuleAction['type'], string>> = {
  set_category: 'Set category',
  rename_payee: 'Rename payee',
  send_to_review: 'Send to Review',
  add_tag: 'Add tag',
  mark_transfer_to: 'Mark as transfer with',
}

let lastKey = 0

export function newCondition(type: RuleCondition['type'] = 'payee_is'): ConditionFields {
  return { key: (lastKey += 1), type, value: '', to: '', direction: 'out' }
}

/** A line for what `actions` don't do yet: a category, then a payee, then tags *(agent)*. */
export function newAction(actions: readonly ActionFields[] = []): ActionFields {
  const has = (...types: RuleAction['type'][]) => actions.some(({ type }) => types.includes(type))
  const type = !has('set_category', 'send_to_review', 'mark_transfer_to')
    ? 'set_category'
    : has('rename_payee')
      ? 'add_tag'
      : 'rename_payee'
  return { key: (lastKey += 1), type, value: '' }
}

/** An empty form: one condition and one action, still to fill in. */
export function blankRule(): RuleFields {
  return { name: '', conditions: [newCondition()], actions: [newAction()] }
}

function conditionFields(condition: RuleCondition, money: Money): ConditionFields {
  const fields = newCondition(condition.type)
  const amounts = (...minors: number[]): Partial<ConditionFields> => {
    const total = minors.every((minor) => minor >= 0) && minors.some((minor) => minor > 0) ? 1 : -1
    const [value = '', to = ''] = minors.map(
      (minor) => `${inDirection(minor, total) < 0 ? '-' : ''}${amountText(minor, money)}`,
    )
    return { direction: total > 0 ? 'in' : 'out', value, to }
  }
  switch (condition.type) {
    case 'payee_is':
      return { ...fields, value: String(condition.payee_id) }
    case 'account_is':
      return { ...fields, value: String(condition.account_id) }
    case 'description_matches':
      return { ...fields, value: condition.pattern }
    case 'description_contains':
    case 'bank_category_is':
    case 'bank_category_contains':
      return { ...fields, value: condition.text }
    case 'amount_is':
      return { ...fields, ...amounts(condition.amount_minor) }
    case 'amount_between':
      return { ...fields, ...amounts(condition.from_minor, condition.to_minor) }
    case 'money_in':
    case 'money_out':
      return fields
  }
}

function actionFields(action: RuleAction): ActionFields {
  const value = (() => {
    switch (action.type) {
      case 'set_category':
        return String(action.category_id)
      case 'rename_payee':
        return String(action.payee_id)
      case 'add_tag':
        return String(action.tag_id)
      case 'mark_transfer_to':
        return String(action.account_id)
      case 'send_to_review':
        return ''
    }
  })()
  return { key: (lastKey += 1), type: action.type, value }
}

/** The form for changing `rule`, or starting from a suggested one. */
export function ruleFields(rule: RuleContent, money: Money): RuleFields {
  return {
    name: rule.name,
    conditions: rule.conditions.map((condition) => conditionFields(condition, money)),
    actions: rule.actions.map(actionFields),
  }
}

/** The condition as the API takes it, or what's missing, in words. */
function readCondition(fields: ConditionFields, money: Money): RuleCondition | string {
  const { type, value } = fields
  const amount = (text: string) => {
    const typed = parseMoney(text, money)
    return typed === null ? null : inDirection(typed, fields.direction === 'out' ? -1 : 1)
  }
  const unread = `Enter an amount, like ${formatMoney(1250, money)}.`
  switch (type) {
    case 'payee_is':
      return value === '' ? 'Choose a payee.' : { type, payee_id: Number(value) }
    case 'account_is':
      return value === '' ? 'Choose an account.' : { type, account_id: Number(value) }
    case 'description_matches':
      return value === '' ? 'Enter a pattern.' : { type, pattern: value }
    case 'description_contains':
    case 'bank_category_is':
    case 'bank_category_contains':
      return value.trim() === '' ? 'Enter the text to look for.' : { type, text: value }
    case 'amount_is': {
      const amount_minor = amount(value)
      return amount_minor === null ? unread : { type, amount_minor }
    }
    case 'amount_between': {
      const [from_minor, to_minor] = [amount(value), amount(fields.to)]
      return from_minor === null || to_minor === null ? unread : { type, from_minor, to_minor }
    }
    case 'money_in':
    case 'money_out':
      return { type }
  }
}

function readAction({ type, value }: ActionFields): RuleAction | string {
  const id = Number(value)
  switch (type) {
    case 'set_category':
      return value === '' ? 'Choose a category.' : { type, category_id: id }
    case 'rename_payee':
      return value === '' ? 'Choose a payee.' : { type, payee_id: id }
    case 'add_tag':
      return value === '' ? 'Choose a tag.' : { type, tag_id: id }
    case 'mark_transfer_to':
      return value === '' ? 'Choose an account.' : { type, account_id: id }
    case 'send_to_review':
      return { type }
  }
}

/** Every line read, or the first problem. */
function readAll<T extends object>(read: readonly (T | string)[]): T[] | string {
  const problem = read.find((one) => typeof one === 'string')
  return problem ?? read.filter((one) => typeof one !== 'string')
}

/**
 * The form read into what the API takes, or what's wrong, named by the API's field names so the
 * server's own errors land in the same places.
 */
export function readRule(
  fields: RuleFields,
  money: Money,
): { rule: RuleContent } | { errors: RuleErrors } {
  const name = fields.name.trim()
  const conditions = readAll(fields.conditions.map((one) => readCondition(one, money)))
  const actions = readAll(fields.actions.map(readAction))
  if (name === '' || typeof conditions === 'string' || typeof actions === 'string') {
    return {
      errors: {
        ...(name === '' && { name: 'Enter a name.' }),
        ...(typeof conditions === 'string' && { conditions }),
        ...(typeof actions === 'string' && { actions }),
      },
    }
  }
  return { rule: { name, conditions, actions } }
}

/** "1 past transaction", "2 past transactions"; without `kind`, just "2 transactions". */
export function countTransactions(count: number, kind = ''): string {
  const what = `${kind ? `${kind} ` : ''}transaction`
  return `${String(count)} ${what}${count === 1 ? '' : 's'}`
}
