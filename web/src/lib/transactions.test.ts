import { describe, expect, it } from 'vitest'
import type { TransactionRow } from '@/api/transactions'
import {
  categoryLabel,
  countedNote,
  dateRangeLabel,
  groupByDate,
  isFiltered,
  isUncategorized,
  payeeLabel,
  readFilter,
  sourceLabel,
  statusLabel,
  withFilter,
} from './transactions'

function row(id: number, fields: Partial<TransactionRow> = {}): TransactionRow {
  return {
    id,
    date: '2026-01-05',
    amount_minor: -1250,
    status: 'posted',
    payee: 'Corner Market',
    raw_description: 'CORNER MKT 01',
    account_id: 1,
    account: 'Checking',
    category_id: null,
    category: null,
    split: false,
    split_categories: 0,
    transfer_account: null,
    transfer_account_id: null,
    tags: [],
    manual: false,
    sync_flag: null,
    ...fields,
  }
}

describe('payeeLabel', () => {
  it('is the payee, or what the bank sent without one', () => {
    expect(payeeLabel(row(1))).toBe('Corner Market')
    expect(payeeLabel(row(1, { payee: null }))).toBe('CORNER MKT 01')
  })
})

describe('categoryLabel', () => {
  it('names the category, a split, or says Uncategorized', () => {
    expect(categoryLabel(row(1, { category_id: 3, category: 'Groceries' }))).toBe('Groceries')
    expect(categoryLabel(row(1, { split: true, split_categories: 3 }))).toBe('Split · 3 categories')
    expect(categoryLabel(row(1, { split: true, split_categories: 1 }))).toBe('Split · 1 category')
    expect(categoryLabel(row(1))).toBe('Uncategorized')
  })

  it('names the other account of a transfer leg, by which way the money went', () => {
    expect(categoryLabel(row(1, { transfer_account: 'Savings' }))).toBe('Transfer to Savings')
    expect(categoryLabel(row(1, { transfer_account: 'Savings', amount_minor: 500 }))).toBe(
      'Transfer from Savings',
    )
    expect(isUncategorized(row(1, { transfer_account: 'Savings' }))).toBe(false)
    expect(isUncategorized(row(1))).toBe(true)
  })
})

describe('groupByDate', () => {
  it('makes one group a day, in the order given', () => {
    const rows = [
      row(3, { date: '2026-01-05' }),
      row(2, { date: '2026-01-05' }),
      row(1, { date: '2026-01-02' }),
    ]
    expect(groupByDate(rows).map((day) => [day.date, day.rows.map((r) => r.id)])).toEqual([
      ['2026-01-05', [3, 2]],
      ['2026-01-02', [1]],
    ])
    expect(groupByDate([])).toEqual([])
  })
})

describe('statusLabel and sourceLabel', () => {
  it('name each status and source', () => {
    expect(statusLabel('pending')).toBe('Pending')
    expect(statusLabel('posted')).toBe('Posted')
    expect(sourceLabel('provider')).toBe('Bank')
    expect(sourceLabel('import')).toBe('Import')
    expect(sourceLabel('manual')).toBe('Manual')
  })
})

describe('readFilter', () => {
  it('takes the search and filters from the query, skipping blanks and anything else', () => {
    expect(
      readFilter({
        q: 'corner',
        account: '3',
        category: 'uncategorized',
        from: '2026-01-01',
        to: '',
        tag: ['2', '5'],
        undecided: 'true',
        page: '4',
      }),
    ).toEqual({
      q: 'corner',
      account: '3',
      category: 'uncategorized',
      from: '2026-01-01',
      tag: '2',
      undecided: 'true',
    })
    expect(readFilter({ q: '  ', account: null, tag: [] })).toEqual({})
  })
})

describe('withFilter', () => {
  it('sets one, or drops it when blank, leaving the others', () => {
    const filter = { q: 'corner', account: '3' }
    expect(withFilter(filter, 'tag', '2')).toEqual({ q: 'corner', account: '3', tag: '2' })
    expect(withFilter(filter, 'account', '4')).toEqual({ q: 'corner', account: '4' })
    expect(withFilter(filter, 'account', '')).toEqual({ q: 'corner' })
    expect(withFilter(filter, 'q', undefined)).toEqual({ account: '3' })
    expect(filter).toEqual({ q: 'corner', account: '3' })
  })
})

describe('isFiltered', () => {
  it('is whether the search or any filter is set', () => {
    expect(isFiltered({})).toBe(false)
    expect(isFiltered({ q: 'x' })).toBe(true)
    expect(isFiltered({ undecided: 'true' })).toBe(true)
  })
})

describe('dateRangeLabel', () => {
  const day = (date: string) => `<${date}>`
  it('names either end or both, or is null with neither', () => {
    expect(dateRangeLabel({ from: '2026-01-01', to: '2026-01-31' }, day)).toBe(
      '<2026-01-01> – <2026-01-31>',
    )
    expect(dateRangeLabel({ from: '2026-01-01' }, day)).toBe('From <2026-01-01>')
    expect(dateRangeLabel({ to: '2026-01-31' }, day)).toBe('Until <2026-01-31>')
    expect(dateRangeLabel({ q: 'x' }, day)).toBeNull()
  })
})

describe('the note on what counts in budgets', () => {
  const groups = [
    {
      id: 1,
      name: 'Food',
      categories: [
        { id: 7, name: 'Groceries' },
        { id: 8, name: 'Water' },
      ],
    },
  ]

  it('is only on a list narrowed to it', () => {
    expect(countedNote({ category: '7' }, groups)).toBeNull()
  })

  it('says why the rows needn’t add up at a glance, and what the group leaves out', () => {
    const note = countedNote({ counted: 'true', group: '1', except: '8' }, groups)
    expect(note).toContain('only its lines in Food count')
    expect(note).toContain('Left out, as budgeted over several months: Water.')
    expect(countedNote({ counted: 'true', category: '7' }, groups)).toContain('in Groceries')
  })

  it('speaks of split lines only while a category or group is picked', () => {
    expect(countedNote({ counted: 'true' }, groups)).not.toContain('split')
    expect(countedNote({ counted: 'true', group: '1' }, [])).toContain('in that category or group')
  })

  it('says nothing of splits for uncategorized rows, which have none', () => {
    expect(countedNote({ counted: 'true', category: 'uncategorized' }, groups)).not.toContain(
      'split',
    )
  })
})
