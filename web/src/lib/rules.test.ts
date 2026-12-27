import { describe, expect, it } from 'vitest'
import type { RuleAction, RuleCondition } from '@/api/rules'
import { categoryNames, describeActions, describeConditions, namesById } from './rules'

const names = {
  payees: namesById([{ id: 1, name: 'Corner Market' }]),
  accounts: namesById([{ id: 2, name: 'Fake Savings' }]),
  categories: namesById([{ id: 3, name: 'Groceries' }]),
  tags: namesById([{ id: 4, name: 'weekly' }]),
}
const money = { currency: 'USD', locale: 'en-US' }

describe('describeConditions', () => {
  it.each<[RuleCondition, string]>([
    [{ type: 'payee_is', payee_id: 1 }, 'payee is Corner Market'],
    [{ type: 'payee_is', payee_id: 9 }, 'payee is unknown'],
    [{ type: 'description_contains', text: 'demo' }, 'description contains “demo”'],
    [
      { type: 'description_matches', pattern: '^demo \\d+' },
      'description matches the pattern “^demo \\d+”',
    ],
    [{ type: 'amount_is', amount_minor: -4210 }, 'amount is −$42.10'],
    [{ type: 'amount_is', amount_minor: 4210 }, 'amount is +$42.10'],
    // Either order means the same.
    [
      { type: 'amount_between', from_minor: -500, to_minor: -2000 },
      'amount is from −$20.00 to −$5.00',
    ],
    [{ type: 'money_in' }, 'it’s money in'],
    [{ type: 'money_out' }, 'it’s money out'],
    [{ type: 'account_is', account_id: 2 }, 'account is Fake Savings'],
    [{ type: 'bank_category_is', text: 'Gas' }, 'bank category is “Gas”'],
    [{ type: 'bank_category_contains', text: 'Gas' }, 'bank category contains “Gas”'],
  ])('puts %j in words', (condition, words) => {
    expect(describeConditions([condition], names, money)).toBe(`If ${words}`)
  })

  it('joins them, since all must match', () => {
    expect(
      describeConditions([{ type: 'payee_is', payee_id: 1 }, { type: 'money_out' }], names, money),
    ).toBe('If payee is Corner Market and it’s money out')
  })
})

describe('describeActions', () => {
  it.each<[RuleAction, string]>([
    [{ type: 'set_category', category_id: 3 }, 'set category to Groceries'],
    [{ type: 'rename_payee', payee_id: 1 }, 'rename payee to Corner Market'],
    [{ type: 'send_to_review' }, 'send to Review'],
    [{ type: 'add_tag', tag_id: 4 }, 'add tag #weekly'],
    [{ type: 'mark_transfer_to', account_id: 2 }, 'mark as a transfer with Fake Savings'],
  ])('puts %j in words', (action, words) => {
    expect(describeActions([action], names)).toBe(`Then ${words}`)
  })

  it('lists them all', () => {
    expect(
      describeActions([{ type: 'send_to_review' }, { type: 'add_tag', tag_id: 4 }], names),
    ).toBe('Then send to Review, add tag #weekly')
  })
})

describe('categoryNames', () => {
  it('adds the group only to a name two groups share', () => {
    const groups = [
      {
        name: 'Food',
        categories: [
          { id: 1, name: 'Other' },
          { id: 2, name: 'Groceries' },
        ],
      },
      { name: 'Fun', categories: [{ id: 3, name: 'Other' }] },
    ]
    expect([...categoryNames(groups)]).toEqual([
      [1, 'Other (Food)'],
      [2, 'Groceries'],
      [3, 'Other (Fun)'],
    ])
  })

  it('has none before anything loads', () => {
    expect(categoryNames().size + namesById().size).toBe(0)
  })
})
