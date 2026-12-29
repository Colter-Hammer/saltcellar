import { describe, expect, it } from 'vitest'
import type { Budget } from '@/api/budgets'
import {
  addMonths,
  type BudgetFields,
  budgetFor,
  capAt,
  capWarningText,
  firstWindows,
  formatMonth,
  formatWindow,
  monthsBetween,
  openingWindow,
  periodOf,
  periodText,
  readChange,
  readNew,
  readSubject,
  standing,
  subjectOf,
  subjectValue,
  targetAt,
  windowAt,
  windowChoices,
} from './budgets'

const formatting = { currency: 'USD', locale: 'en-US' }

const budget = (id: number, extra: Partial<Budget> = {}): Budget => ({
  id,
  category_id: null,
  group_id: 1,
  period_months: 1,
  start_month: '2027-01',
  repeats: true,
  archived_month: null,
  targets: [{ window_start: '2027-01', target_minor: 10000 }],
  overrides: [],
  ...extra,
})
const category = (id: number, categoryId: number, minor: number, extra: Partial<Budget> = {}) =>
  budget(id, {
    category_id: categoryId,
    targets: [{ window_start: '2027-01', target_minor: minor }],
    ...extra,
  })
const quarterly = { start_month: '2027-02', period_months: 3, repeats: true }
/** Spaces in a formatted range vary with the locale data. */
const plain = (text: string) => text.replace(/[\u2009\u00a0\u202f]/g, ' ')

describe('months', () => {
  it('adds and counts across years', () => {
    expect(addMonths('2027-11', 3)).toBe('2028-02')
    expect(addMonths('2027-01', -1)).toBe('2026-12')
    expect(monthsBetween('2026-12', '2027-02')).toBe(2)
  })

  it('names a month and a window', () => {
    expect(formatMonth('2027-02', 'en-US')).toBe('Feb 2027')
    expect(plain(formatWindow({ first: '2027-02', last: '2027-04' }, 'en-US'))).toBe(
      'Feb – Apr 2027',
    )
    expect(plain(formatWindow({ first: '2027-02', last: '2027-02' }, 'en-US'))).toBe('Feb 2027')
  })
})

describe('windows', () => {
  it('finds a month’s window', () => {
    expect(windowAt(quarterly, '2027-06')).toEqual({ first: '2027-05', last: '2027-07' })
    expect(windowAt(quarterly, '2027-01')).toBeNull()
    expect(windowAt({ ...quarterly, repeats: false }, '2027-05')).toBeNull()
  })

  it('lists the first ones', () => {
    expect(firstWindows(quarterly).map((w) => w.first)).toEqual(['2027-02', '2027-05', '2027-08'])
    expect(firstWindows({ ...quarterly, repeats: false })).toEqual([
      { first: '2027-02', last: '2027-04' },
    ])
  })

  it('opens on the month’s window, or else the first', () => {
    expect(openingWindow(quarterly, '2027-06').first).toBe('2027-05')
    expect(openingWindow(quarterly, '2026-06').first).toBe('2027-02')
    expect(openingWindow({ ...quarterly, repeats: false }, '2028-06').first).toBe('2027-02')
  })

  it('offers a year back and two ahead, and the one opened on', () => {
    const monthly = budget(1, { start_month: '2020-01' })
    const firsts = windowChoices(monthly, '2027-06', '2027-06').map((w) => w.first)
    expect(firsts[0]).toBe('2026-06')
    expect(firsts.at(-1)).toBe('2029-06')
    expect(windowChoices(monthly, '2027-06', '2020-01')[0]?.first).toBe('2020-01')
    const once = budget(2, { ...quarterly, repeats: false })
    expect(windowChoices(once, '2028-01', '2027-02')).toEqual([
      { first: '2027-02', last: '2027-04' },
    ])
  })

  it('takes a window’s own target, or the latest before it', () => {
    const changed = budget(1, {
      targets: [
        { window_start: '2027-01', target_minor: 100 },
        { window_start: '2027-04', target_minor: 200 },
      ],
      overrides: [{ window_start: '2027-05', target_minor: 900 }],
    })
    expect(targetAt(changed, '2027-03')).toBe(100)
    expect(targetAt(changed, '2027-05')).toBe(900)
    expect(targetAt(changed, '2027-06')).toBe(200)
    expect(targetAt(changed, '2026-12')).toBeNull()
  })

  it('says where a budget stands', () => {
    expect(standing(budget(1), '2027-03')).toMatchObject({ when: 'now', target: 10000 })
    expect(standing(budget(1), '2026-03')).toMatchObject({ when: 'later', target: 10000 })
    expect(standing(budget(1, { repeats: false }), '2027-03').when).toBe('ended')
  })
})

it('words a period', () => {
  expect(periodText({ period_months: 1, repeats: true })).toBe('Monthly')
  expect(periodText({ period_months: 6, repeats: true })).toBe('Every 6 months')
  expect(periodText({ period_months: 1, repeats: false })).toBe('One month, once')
  expect(periodText({ period_months: 3, repeats: false })).toBe('3 months, once')
})

it('says what a budget is for', () => {
  expect(subjectOf(budget(1))).toEqual({ kind: 'group', id: 1 })
  expect(subjectOf(category(2, 7, 1))).toEqual({ kind: 'category', id: 7 })
  expect(subjectValue({ kind: 'category', id: 7 })).toBe('category:7')
  expect(readSubject('group:1')).toEqual({ kind: 'group', id: 1 })
  expect(readSubject('')).toBeNull()
})

describe('the budget a subject opens', () => {
  const food = { kind: 'group', id: 1 } as const

  it('is the active one with a window then', () => {
    const list = [budget(1, { archived_month: '2027-06' }), budget(2), category(3, 7, 1)]
    expect(budgetFor(list, food, '2027-03')?.id).toBe(2)
  })

  it('else the next to start, else none', () => {
    const later = budget(2, { start_month: '2027-09' })
    const sooner = budget(3, { start_month: '2027-05', repeats: false })
    const gone = budget(4, { start_month: '2026-01', repeats: false })
    expect(budgetFor([later, sooner, gone], food, '2027-03')?.id).toBe(3)
    expect(budgetFor([gone], food, '2027-03')).toBeUndefined()
  })
})

describe('the cap', () => {
  const list = [
    budget(1),
    category(2, 7, 6000),
    category(3, 8, 3000),
    // Neither a removed budget, one over several months, one not started nor another group's.
    category(4, 9, 9999, { archived_month: '2027-02' }),
    category(5, 10, 9999, { period_months: 3 }),
    category(6, 11, 9999, { start_month: '2028-01' }),
    category(7, 12, 9999, { group_id: 2 }),
    category(8, 13, 9999, { targets: [] }),
  ]

  it('adds up the monthly category limits', () => {
    expect(capAt(list, 1, '2027-01')).toEqual({
      cap: 10000,
      limits: [
        { categoryId: 7, target: 6000 },
        { categoryId: 8, target: 3000 },
      ],
      total: 9000,
      over: false,
    })
  })

  it('counts the draft in place of what it replaces', () => {
    const draft = { subject: { kind: 'category', id: 7 }, groupId: 1, periodMonths: 1 } as const
    expect(capAt(list, 1, '2027-01', { ...draft, target: 8000 })).toMatchObject({
      total: 11000,
      over: true,
    })
    expect(capAt(list, 1, '2027-01', { ...draft, target: null }).total).toBe(9000)
    expect(capAt(list, 1, '2027-01', { ...draft, groupId: 2, target: 1 }).total).toBe(9000)
    expect(capAt(list, 1, '2027-01', { ...draft, periodMonths: 3, target: 1 }).total).toBe(3000)
  })

  it('has none without a monthly group budget', () => {
    const over = capAt([budget(1, { period_months: 3 }), category(2, 7, 1)], 1, '2027-01')
    expect(over).toMatchObject({ cap: null, over: false })
  })

  it('words the server’s warning', () => {
    expect(
      capWarningText(
        { month: '2027-02', group_target_minor: 10000, categories_target_minor: 11000 },
        'Food',
        formatting,
      ),
    ).toBe("Food's category limits add up to $110.00, more than its $100.00 cap, in Feb 2027.")
  })
})

describe('the form’s fields', () => {
  const fields: BudgetFields = {
    subject: 'group:1',
    amount: '600',
    period: 'monthly',
    months: '3',
    startMonth: '2027-01',
    repeats: true,
  }

  it('read into a new budget', () => {
    expect(readNew(fields, formatting)).toEqual({
      budget: {
        group_id: 1,
        target_minor: 60000,
        period_months: 1,
        start_month: '2027-01',
        repeats: true,
      },
    })
    const over = { ...fields, subject: 'category:7', period: 'months', amount: '0' } as const
    expect(readNew(over, formatting)).toMatchObject({
      budget: { category_id: 7, period_months: 3, target_minor: 0 },
    })
  })

  it('name what is wrong', () => {
    const wrong = { ...fields, subject: '', amount: '-1', period: 'months', months: '1' } as const
    expect(readNew(wrong, formatting)).toEqual({
      errors: {
        category_id: 'Choose a group or a category.',
        target_minor: 'Enter zero or more, like $12.50.',
        period_months: 'Enter 2 to 120 months, or pick Monthly.',
      },
    })
    expect(periodOf({ period: 'months', months: '2.5' })).toBeNull()
    expect(periodOf({ period: 'months', months: '121' })).toBeNull()
  })

  it('read into a change', () => {
    const change = { amount: '5', scope: 'this_window', windowStart: '2027-03' } as const
    expect(readChange(change, formatting)).toEqual({
      change: { applies_to: 'this_window', window_start: '2027-03', target_minor: 500 },
    })
    expect(readChange({ amount: '', scope: '', windowStart: '2027-03' }, formatting)).toEqual({
      errors: {
        target_minor: 'Enter zero or more, like $12.50.',
        applies_to: 'Choose which windows the amount is for.',
      },
    })
  })
})
