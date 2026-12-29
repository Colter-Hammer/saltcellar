import { describe, expect, it } from 'vitest'
import type { BudgetProgress, GroupActual } from '@/api/budgets'
import {
  barStatus,
  budgetedGroups,
  filled,
  leftOut,
  monthChoices,
  readMonth,
  spentLink,
} from './budgetScreen'

const usd = { currency: 'USD', locale: 'en-US' }

const progress = (spent: number, extra: Partial<BudgetProgress> = {}): BudgetProgress => ({
  window: { first: '2027-03', last: '2027-03' },
  target_minor: 10000,
  spent_minor: spent,
  elapsed_share: 0.5,
  status: 'on_track',
  color: 'accent',
  ...extra,
})

const words = (of: BudgetProgress) => barStatus(of, usd).map((s) => s.words)

describe('the month in the address', () => {
  it('reads only a month', () => {
    expect(readMonth('2027-03')).toBe('2027-03')
    for (const other of [undefined, '', '2027-13', '2027-3', '0000-01', ['2027-03']]) {
      expect(readMonth(other)).toBeUndefined()
    }
  })

  it('lists three years back to one ahead, and a month outside them', () => {
    const choices = monthChoices('2027-03', '2027-03')
    expect([choices[0], choices.at(-1), choices.length]).toEqual(['2024-03', '2028-03', 49])
    expect(monthChoices('2027-03', '2020-01')[0]).toBe('2020-01')
  })
})

describe('a bar', () => {
  it('says its status in words, more than one where both hold', () => {
    expect(words(progress(1000))).toEqual(['On track'])
    expect(words(progress(8000, { status: 'ahead_of_pace' }))).toEqual(['Ahead of pace'])
    expect(words(progress(9500, { color: 'near_limit' }))).toEqual(['Near limit'])
    expect(words(progress(9500, { color: 'near_limit', status: 'ahead_of_pace' }))).toEqual([
      'Near limit',
      'Ahead of pace',
    ])
    expect(words(progress(11200, { color: 'over', status: 'over' }))).toEqual(['$12.00 over'])
  })

  it('fills by the share spent, never past its ends', () => {
    expect(filled(progress(2500))).toBe(0.25)
    expect(filled(progress(20000))).toBe(1)
    expect(filled(progress(-500))).toBe(0)
    expect(filled(progress(0, { target_minor: 0 }))).toBe(0)
    expect(filled(progress(1, { target_minor: 0 }))).toBe(1)
  })
})

describe('where a spent amount goes', () => {
  it('covers the window to its last day, only what counts', () => {
    expect(spentLink({ category: 7 }, { first: '2028-02', last: '2028-02' })).toEqual({
      path: '/transactions',
      query: { category: '7', from: '2028-02-01', to: '2028-02-29', counted: 'true' },
    })
    expect(
      spentLink({ group: 1, except: [3, 4] }, { first: '2027-02', last: '2027-04' }).query,
    ).toEqual({
      group: '1',
      except: '3,4',
      from: '2027-02-01',
      to: '2027-04-30',
      counted: 'true',
    })
    expect(spentLink({ group: 1, except: [] }, progress(0).window).query).not.toHaveProperty(
      'except',
    )
  })
})

describe('the groups listed', () => {
  const group = (extra: Partial<GroupActual>): GroupActual => ({
    group_id: 1,
    name: 'Food',
    icon: null,
    hidden: false,
    month_spent_minor: 0,
    budget: null,
    categories: [],
    ...extra,
  })
  const category = (id: number, months: number) => ({
    category_id: id,
    name: 'Water',
    hidden: false,
    budget: { budget_id: id, period_months: months, progress: progress(0) },
  })

  it('are those with a budget of their own or in them', () => {
    const capped = group({
      group_id: 2,
      budget: { budget_id: 1, period_months: 1, progress: progress(0) },
    })
    const limited = group({ group_id: 3, categories: [category(7, 1)] })
    expect(budgetedGroups([group({}), capped, limited])).toEqual([capped, limited])
  })

  it('leave out of their month the categories budgeted over several', () => {
    expect(leftOut(group({ categories: [category(7, 1), category(8, 3)] }))).toEqual([8])
  })
})
