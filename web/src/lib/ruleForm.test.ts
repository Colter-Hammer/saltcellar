import { expect, it } from 'vitest'
import type { Rule, RuleAction, RuleCondition } from '@/api/rules'
import {
  type ActionFields,
  blankRule,
  type ConditionFields,
  countTransactions,
  newAction,
  newCondition,
  readRule,
  ruleFields,
} from './ruleForm'

const EUROS = { currency: 'EUR', locale: 'de-DE' }

const everyCondition: RuleCondition[] = [
  { type: 'payee_is', payee_id: 3 },
  { type: 'account_is', account_id: 4 },
  { type: 'description_contains', text: ' shop' },
  { type: 'description_matches', pattern: '^shop\\s' },
  { type: 'bank_category_is', text: 'Gas' },
  { type: 'bank_category_contains', text: 'fuel' },
  { type: 'money_in' },
  { type: 'money_out' },
  { type: 'amount_is', amount_minor: -1250 },
  { type: 'amount_is', amount_minor: 1250 },
  { type: 'amount_is', amount_minor: 0 },
  { type: 'amount_between', from_minor: -2000, to_minor: -500 },
  { type: 'amount_between', from_minor: 0, to_minor: 500 },
  { type: 'amount_between', from_minor: -2000, to_minor: 500 },
]
const everyAction: RuleAction[] = [
  { type: 'set_category', category_id: 5 },
  { type: 'rename_payee', payee_id: 6 },
  { type: 'add_tag', tag_id: 7 },
  { type: 'mark_transfer_to', account_id: 8 },
  { type: 'send_to_review' },
]

function condition(fields: Partial<ConditionFields>) {
  const rule = { ...blankRule(), name: 'Fake', conditions: [{ ...newCondition(), ...fields }] }
  rule.actions = [{ ...newAction(), type: 'send_to_review' }]
  const read = readRule(rule, EUROS)
  return 'rule' in read ? read.rule.conditions[0] : read.errors.conditions
}

function action(fields: Partial<ActionFields>) {
  const rule = { ...blankRule(), name: 'Fake', actions: [{ ...newAction(), ...fields }] }
  rule.conditions = [newCondition('money_out')]
  const read = readRule(rule, EUROS)
  return 'rule' in read ? read.rule.actions[0] : read.errors.actions
}

it('reads a rule back as it was', () => {
  const rule: Rule = {
    id: 1,
    name: 'Fake rule',
    enabled: true,
    conditions: everyCondition,
    actions: everyAction,
  }
  const { name, conditions, actions } = rule
  expect(readRule(ruleFields(rule, EUROS), EUROS)).toEqual({ rule: { name, conditions, actions } })
})

it('types amounts in their direction, with a minus for the other', () => {
  const amounts = (from_minor: number, to_minor: number) => {
    const conditions: RuleCondition[] = [{ type: 'amount_between', from_minor, to_minor }]
    const rule = { id: 1, name: 'Fake', enabled: true, conditions, actions: [] }
    const { direction, value, to } = ruleFields(rule, EUROS).conditions[0] ?? newCondition()
    return [direction, value, to]
  }
  expect(amounts(-2000, -500)).toEqual(['out', '20,00', '5,00'])
  expect(amounts(500, 2000)).toEqual(['in', '5,00', '20,00'])
  expect(amounts(-2000, 500)).toEqual(['out', '20,00', '-5,00'])
})

it('says what each condition still needs', () => {
  for (const [type, problem] of [
    ['payee_is', 'Choose a payee.'],
    ['account_is', 'Choose an account.'],
    ['description_contains', 'Enter the text to look for.'],
    ['description_matches', 'Enter a pattern.'],
    ['bank_category_is', 'Enter the text to look for.'],
    ['bank_category_contains', 'Enter the text to look for.'],
    ['amount_is', 'Enter an amount, like 12,50\u00a0€.'],
    ['amount_between', 'Enter an amount, like 12,50\u00a0€.'],
  ] as const) {
    expect(condition({ type })).toBe(problem)
  }
  expect(condition({ type: 'amount_between', value: '5' })).toContain('Enter an amount')
})

it('says what each action still needs', () => {
  for (const [type, problem] of [
    ['set_category', 'Choose a category.'],
    ['rename_payee', 'Choose a payee.'],
    ['add_tag', 'Choose a tag.'],
    ['mark_transfer_to', 'Choose an account.'],
  ] as const) {
    expect(action({ type })).toBe(problem)
  }
})

it('names every part that’s wrong at once', () => {
  expect(readRule(blankRule(), EUROS)).toEqual({
    errors: {
      name: 'Enter a name.',
      conditions: 'Choose a payee.',
      actions: 'Choose a category.',
    },
  })
})

it('adds an action for what the rule doesn’t do yet', () => {
  const first = newAction()
  const second = newAction([first])
  const third = newAction([first, second])
  expect([first, second, third].map(({ type }) => type)).toEqual([
    'set_category',
    'rename_payee',
    'add_tag',
  ])
  expect(new Set([first.key, second.key, third.key]).size).toBe(3)
})

it('counts transactions in words', () => {
  expect(countTransactions(1, 'past')).toBe('1 past transaction')
  expect(countTransactions(0)).toBe('0 transactions')
})
