import { describe, expect, it } from 'vitest'
import type { CategoryGroup } from '@/api/categories'
import type { ActualAccount, ActualCategory, ActualImport } from '@/api/imports'
import {
  type AccountChoice,
  accountProblems,
  commitRequest,
  describeDone,
  describePreview,
  describeRules,
  describeSlips,
  fromSameAsValue,
  sameAsValue,
  describeUpload,
  chosenCategory,
  goesToCategory,
  LATER,
  offeredCategories,
  searchCategories,
  startAccountChoices,
  startCategoryChoices,
  startingGroup,
  TRANSFER,
  usedCategories,
} from './import'

const upload = {
  id: 'abc',
  budget_name: 'Example Household',
  accounts: 5,
  transactions: 1234,
  categories: 7,
  first_date: '2025-01-01',
  last_date: '2026-01-05',
}

describe('describeUpload', () => {
  it('counts and dates the export in the locale', () => {
    expect(describeUpload(upload, { locale: 'en-US' })).toEqual({
      counts: '1,234 transactions · 5 accounts · 7 categories',
      dates: 'Jan 1, 2025 – Jan 5, 2026',
    })
    expect(describeUpload(upload, { locale: 'de-DE' }).counts).toBe(
      '1.234 transactions · 5 accounts · 7 categories',
    )
  })

  it('says one of each in the singular', () => {
    const one = { ...upload, transactions: 1, accounts: 1, categories: 1 }
    expect(describeUpload(one, { locale: 'en-US' }).counts).toBe(
      '1 transaction · 1 account · 1 category',
    )
  })

  it('says when there are no transactions to date', () => {
    const none = { ...upload, transactions: 0, first_date: null, last_date: null }
    expect(describeUpload(none, { locale: 'en-US' })).toEqual({
      counts: '0 transactions · 5 accounts · 7 categories',
      dates: 'No transactions',
    })
  })
})

function account(id: string, changes: Partial<ActualAccount> = {}): ActualAccount {
  return {
    id,
    name: `Account ${id}`,
    closed: false,
    off_budget: false,
    rows: 10,
    balance_minor: 0,
    type: 'checking',
    role: 'budgeted',
    same_as: null,
    same_as_waiting: null,
    ...changes,
  }
}

function category(
  id: string,
  name: string,
  rows: [string, number][],
  changes: Partial<ActualCategory> = {},
): ActualCategory {
  return {
    id,
    name,
    group: 'Everyday',
    income: false,
    rows: rows.map(([account_id, count]) => ({ account_id, rows: count })),
    ...changes,
  }
}

const plan: ActualImport = {
  id: 'abc',
  budget_name: 'Example Household',
  accounts: [
    account('checking', { name: 'Everyday checking' }),
    account('card', { name: 'Rewards card', type: 'credit_card', same_as: 7 }),
    account('brokerage', { name: 'Brokerage', type: 'investment', role: 'tracking' }),
  ],
  categories: [
    category('groceries', 'Groceries', [
      ['checking', 3],
      ['card', 14],
    ]),
    category('fuel', 'Fuel', [['card', 12]]),
    category('invest', 'Investing', [['brokerage', 1]]),
  ],
  app_accounts: [{ id: 7, name: 'Shared card' }],
  waiting_accounts: [
    { external_account_id: 'ACT-demo-savings', name: 'Demo Savings', institution: null },
  ],
}

describe('the account choices', () => {
  it('start on Create new with what the server guessed, or Same as its match', () => {
    const choices = startAccountChoices(plan)
    expect(choices.checking).toEqual({
      action: 'create',
      name: 'Everyday checking',
      type: 'checking',
      role: 'budgeted',
      balancesOnly: false,
      sameAs: null,
      track: null,
    })
    expect(choices.card).toMatchObject({ action: 'same', sameAs: 7, type: 'credit_card' })
    expect(choices.brokerage).toMatchObject({ action: 'create', role: 'tracking' })
  })

  it('have no problems as they start', () => {
    expect(accountProblems(plan, startAccountChoices(plan))).toEqual({})
  })

  it('need a name no other account has, in any case', () => {
    const choices = startAccountChoices(plan)
    const create = (name: string): AccountChoice => ({
      action: 'create',
      name,
      type: 'checking',
      role: 'budgeted',
      balancesOnly: false,
      sameAs: null,
      track: null,
    })
    expect(
      accountProblems(plan, { ...choices, checking: create('  '), card: create('shared CARD ') }),
    ).toEqual({ checking: 'Enter a name.', card: 'Another account has this name.' })
    expect(accountProblems(plan, { ...choices, checking: create('Brokerage') })).toEqual({
      checking: 'Another account has this name.',
      brokerage: 'Another account has this name.',
    })
    // A skipped account's name is free.
    const skipped = { ...create('Brokerage'), action: 'skip' as const }
    expect(accountProblems(plan, { ...choices, checking: skipped })).toEqual({})
  })

  it('need an account to be the same as', () => {
    const choices = startAccountChoices(plan)
    const same = { ...choices.card, action: 'same', sameAs: null } as AccountChoice
    expect(accountProblems(plan, { ...choices, card: same })).toEqual({
      card: 'Choose the account it’s the same as.',
    })
    // A waiting bank account will do.
    const bank = { ...same, track: 'ACT-demo-savings' }
    expect(accountProblems(plan, { ...choices, card: bank })).toEqual({})
  })

  it('start on Same as the waiting bank account the server matched', () => {
    const matched = {
      ...plan,
      accounts: [account('savings', { same_as_waiting: 'ACT-demo-savings' })],
    }
    expect(startAccountChoices(matched).savings).toMatchObject({
      action: 'same',
      sameAs: null,
      track: 'ACT-demo-savings',
    })
  })

  it('read and write the Same as picker', () => {
    expect(sameAsValue({ sameAs: 7, track: null })).toBe('app:7')
    expect(sameAsValue({ sameAs: null, track: 'ACT-1' })).toBe('bank:ACT-1')
    expect(sameAsValue({ sameAs: null, track: null })).toBe('')
    expect(fromSameAsValue('app:7')).toEqual({ sameAs: 7, track: null })
    expect(fromSameAsValue('bank:ACT-1')).toEqual({ sameAs: null, track: 'ACT-1' })
    expect(fromSameAsValue('')).toEqual({ sameAs: null, track: null })
  })
})

describe('the categories step 3 lists', () => {
  it('are those the imported accounts use, with their rows there', () => {
    const choices = startAccountChoices(plan)
    expect(usedCategories(plan, choices).map((used) => [used.category.id, used.rows])).toEqual([
      ['groceries', 17],
      ['fuel', 12],
      ['invest', 1],
    ])
  })

  it('lose a skipped or balances-only account’s rows, and categories only it used', () => {
    const choices = startAccountChoices(plan)
    const skip = { ...choices, card: { ...choices.card, action: 'skip' } as AccountChoice }
    const balancesOnly = {
      ...skip,
      brokerage: { ...choices.brokerage, balancesOnly: true } as AccountChoice,
    }
    expect(usedCategories(plan, balancesOnly).map((used) => [used.category.id, used.rows])).toEqual(
      [['groceries', 3]],
    )
  })
})

const groups: CategoryGroup[] = [
  {
    id: 1,
    name: 'Food',
    kind: 'expense',
    hidden: false,
    categories: [
      { id: 11, name: 'Groceries', hidden: false },
      { id: 12, name: 'Restaurants', hidden: true },
    ],
  },
  {
    id: 2,
    name: 'Everyday',
    kind: 'expense',
    hidden: false,
    categories: [{ id: 21, name: 'groceries', hidden: false }],
  },
  {
    id: 3,
    name: 'Old',
    kind: 'expense',
    hidden: true,
    categories: [{ id: 31, name: 'Fuel', hidden: false }],
  },
  { id: 4, name: 'Pay', kind: 'income', hidden: false, categories: [] },
]

describe('the Goes to picker', () => {
  it('offers the shown categories in shown groups', () => {
    expect(offeredCategories(groups)).toEqual([
      { id: 1, name: 'Food', categories: [{ id: 11, name: 'Groceries', hidden: false }] },
      { id: 2, name: 'Everyday', categories: [{ id: 21, name: 'groceries', hidden: false }] },
    ])
  })

  it('finds them by any words of the category and its group', () => {
    const found = (query: string) =>
      searchCategories(groups, query).flatMap((group) => group.categories.map(({ id }) => id))
    expect(found(' ')).toEqual([11, 21])
    expect(found('GROC')).toEqual([11, 21])
    expect(found('gro food')).toEqual([11])
    expect(found('fuel')).toEqual([])
  })

  it('starts on a category of the same name, in a group of the same name first', () => {
    const choices = startCategoryChoices(plan, groups, {})
    expect(choices).toEqual({ groceries: goesToCategory(21), fuel: LATER, invest: LATER })
    const elsewhere = {
      ...plan,
      categories: [category('groceries', 'GROCERIES', [], { group: 'X' })],
    }
    expect(startCategoryChoices(elsewhere, groups, {})).toEqual({ groceries: 'category:11' })
  })

  it('keeps the choices made already', () => {
    expect(startCategoryChoices(plan, groups, { groceries: 'transfer' })).toMatchObject({
      groceries: 'transfer',
    })
  })
})

describe('+ New category', () => {
  it('starts in the group of the same name, else the first of its kind, else a new one', () => {
    const fuel = category('fuel', 'Fuel', [], { group: 'everyday' })
    expect(startingGroup(fuel, groups)).toBe(2)
    expect(startingGroup({ ...fuel, group: 'Car' }, groups)).toBe(1)
    expect(startingGroup({ ...fuel, group: 'Income', income: true }, groups)).toBe(4)
    expect(startingGroup({ ...fuel, group: 'Old' }, groups)).toBe(1)
    expect(startingGroup(fuel, [])).toBeNull()
  })
})

describe('the commit', () => {
  it('sends every account choice and where each used category goes', () => {
    const change = (id: string, choice: AccountChoice): AccountChoice => {
      if (id === 'checking') return { ...choice, name: '  Checking  ' }
      if (id === 'brokerage') return { ...choice, action: 'skip', sameAs: 3 }
      return choice
    }
    const accounts = Object.fromEntries(
      Object.entries(startAccountChoices(plan)).map(([id, choice]) => [id, change(id, choice)]),
    )
    const categories = { groceries: goesToCategory(4), fuel: TRANSFER, invest: LATER }
    expect(commitRequest(plan, accounts, categories, 'export.zip')).toEqual({
      file_name: 'export.zip',
      accounts: [
        {
          actual_id: 'checking',
          action: 'create',
          name: 'Checking',
          type: 'checking',
          role: 'budgeted',
          balances_only: false,
          same_as: null,
          track: null,
        },
        {
          actual_id: 'card',
          action: 'same',
          name: 'Rewards card',
          type: 'credit_card',
          role: 'budgeted',
          balances_only: false,
          same_as: 7,
          track: null,
        },
        {
          actual_id: 'brokerage',
          action: 'skip',
          name: 'Brokerage',
          type: 'investment',
          role: 'tracking',
          balances_only: false,
          same_as: null,
          track: null,
        },
      ],
      // Investing is only the skipped brokerage's, so it isn't sent.
      categories: [
        { actual_id: 'groceries', goes_to: 'category', category_id: 4 },
        { actual_id: 'fuel', goes_to: 'transfer', category_id: null },
      ],
      new_rows: [],
    })
    // A category with no choice yet goes to Decide later.
    expect(commitRequest(plan, accounts, {}, 'export.zip').categories[0]).toEqual({
      actual_id: 'groceries',
      goes_to: 'later',
      category_id: null,
    })
  })

  it('tracks a waiting bank account with the role chosen, and sends the rows said to be new', () => {
    const accounts = {
      ...startAccountChoices(plan),
      checking: {
        ...startAccountChoices(plan).checking,
        action: 'same',
        track: 'ACT-demo-savings',
        role: 'tracking',
        balancesOnly: true,
      } as AccountChoice,
    }
    const request = commitRequest(plan, accounts, {}, 'export.zip', ['a1'])
    expect(request.accounts[0]).toMatchObject({
      action: 'track',
      track: 'ACT-demo-savings',
      role: 'tracking',
      balances_only: true,
      same_as: null,
    })
    expect(request.new_rows).toEqual(['a1'])
    // Tracked balances only, checking brings no rows: groceries counts only the card's.
    expect(usedCategories(plan, accounts).map((used) => [used.category.id, used.rows])).toEqual([
      ['groceries', 14],
      ['fuel', 12],
      ['invest', 1],
    ])
  })

  it('previews how many rows are new and how many already here', () => {
    expect(describePreview({ new: 1234, already: 1, check: [] }, 'en-US')).toBe(
      '1,234 rows new, 1 row already here',
    )
  })

  it('sums up what came in', () => {
    const done = {
      batch_id: 1,
      accounts_created: 1,
      accounts: [],
      matched: 0,
      mapped: 1234,
      undecided: 1,
      transfer: 0,
      uncategorized: 2,
      linked_transfers: 0,
      likely_slips: 0,
      slip_payees: 0,
      actual_rules: 0,
      rules_suggested: 0,
    }
    expect(describeDone(done, 'en-US')).toEqual([
      '1 account created',
      '1,234 rows mapped to a category',
      '1 row undecided',
      '0 rows marked transfer',
      '2 rows uncategorized',
      '0 linked transfers',
    ])
    expect(describeDone({ ...done, matched: 4 }, 'en-US')[1]).toBe('4 rows already here')
  })

  it("says what came of Actual's rules, if it has any", () => {
    const rules = (actual_rules: number, rules_suggested: number) =>
      describeRules({ actual_rules, rules_suggested }, 'en-US')
    expect(rules(0, 0)).toBeNull()
    expect(rules(1, 0)).toBe("Actual's 1 rule wasn't copied, since payee history covers it.")
    expect(rules(1234, 0)).toBe(
      "Actual's 1,234 rules weren't copied, since payee history covers them.",
    )
    expect(rules(12, 1)).toBe(
      "Actual's 12 rules weren't copied, since payee history covers them. 1 rule suggested.",
    )
    expect(rules(12, 3)).toContain(' 3 rules suggested.')
  })

  it('says how many likely slips the re-check found, if any', () => {
    const slips = (likely_slips: number, slip_payees: number) =>
      describeSlips({ likely_slips, slip_payees }, 'en-US')
    expect(slips(0, 0)).toBeNull()
    expect(slips(1, 1)).toBe('1 likely slip across 1 payee')
    expect(slips(1234, 56)).toBe('1,234 likely slips across 56 payees')
  })
})

describe('chosenCategory', () => {
  it('is the app category a choice goes to, or null', () => {
    expect(chosenCategory(goesToCategory(12))).toBe(12)
    expect(chosenCategory(LATER)).toBeNull()
    expect(chosenCategory(TRANSFER)).toBeNull()
  })
})
