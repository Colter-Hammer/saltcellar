import { describe, expect, it } from 'vitest'
import type { SpendingReport } from '@/api/reports'
import {
  categoryRows,
  formatShare,
  groupRows,
  positiveRows,
  readGroup,
  type SpendingRow,
} from './spending'

const group = (group_id: number, name: string, ...amounts: number[]) => ({
  group_id,
  name,
  spent_minor: amounts.reduce((sum, amount) => sum + amount, 0),
  categories: amounts.map((spent_minor, i) => ({
    category_id: group_id * 10 + i,
    name: `${name} ${String(i)}`,
    spent_minor,
  })),
})

describe('the ranked rows', () => {
  it('put the most spent first, Uncategorized among them', () => {
    const report: SpendingReport = {
      groups: [group(1, 'Food', 100), group(2, 'Home', 600)],
      uncategorized_minor: 300,
      total_minor: 1000,
    }
    expect(groupRows(report).map((r) => [r.id, r.name, r.minor, r.share])).toEqual([
      [2, 'Home', 600, 0.6],
      [null, 'Uncategorized', 300, 0.3],
      [1, 'Food', 100, 0.1],
    ])
  })

  it('give a net refund no share, and the rest of them all of it', () => {
    const report: SpendingReport = {
      groups: [group(1, 'Fun', -900), group(2, 'Home', 300), group(3, 'Food', 100)],
      uncategorized_minor: null,
      total_minor: -500,
    }
    expect(groupRows(report).map((r) => [r.name, r.share])).toEqual([
      ['Home', 0.75],
      ['Food', 0.25],
      ['Fun', null],
    ])
  })

  it('give no share when nothing was spent', () => {
    expect(categoryRows(group(1, 'Food', 0, -5)).map((r) => r.share)).toEqual([null, null])
  })

  it('rank a group’s categories, their shares of the group', () => {
    expect(categoryRows(group(1, 'Food', 100, 300)).map((r) => [r.id, r.share])).toEqual([
      [11, 0.75],
      [10, 0.25],
    ])
  })
})

describe('the donut’s slices', () => {
  it('keep only the rows that spent something, in order', () => {
    const rows: SpendingRow[] = [
      { id: 2, name: 'Home', minor: 600, share: 0.6 },
      { id: null, name: 'Uncategorized', minor: 300, share: 0.3 },
      { id: 1, name: 'Nothing', minor: 0, share: null },
      { id: 3, name: 'Fun', minor: -900, share: null },
    ]
    expect(positiveRows(rows)).toEqual([rows[0], rows[1]])
    expect(positiveRows(rows).map((row) => row.id)).toEqual([2, null])
    expect(positiveRows([])).toEqual([])
  })
})

describe('what the screen reads and says', () => {
  it('writes shares as whole percentages', () => {
    expect(formatShare(0.606, 'en-US')).toBe('61%')
    expect(formatShare(0.001, 'en-US')).toBe('<1%')
    expect(formatShare(0, 'en-US')).toBe('0%')
  })

  it('reads the group from the address', () => {
    expect(readGroup('12')).toBe(12)
    for (const value of ['0', 'x', '-1', undefined, ['1']]) expect(readGroup(value)).toBeUndefined()
  })
})
