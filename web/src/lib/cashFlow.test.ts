import { describe, expect, it } from 'vitest'
import type { CashFlowMonth } from '@/api/reports'
import { axisMonthLabels, formatCompactMoney, hasParts, isEmptyReport } from './cashFlow'

function month(overrides: Partial<CashFlowMonth> = {}): CashFlowMonth {
  return {
    month: '2026-12',
    income_minor: 0,
    spending_minor: 0,
    saved_minor: 0,
    left_over_minor: 0,
    income_categories: [],
    spending_groups: [],
    uncategorized_minor: null,
    ...overrides,
  }
}

describe('the compact money labels', () => {
  it('uses the currency’s decimal places, thousands, negatives and a real minus', () => {
    const usd = { currency: 'USD', locale: 'en-US' }
    expect(formatCompactMoney(0, usd)).toBe('$0')
    expect(formatCompactMoney(123400, usd)).toBe('$1.2K')
    expect(formatCompactMoney(250000, usd)).toBe('$2.5K')
    expect(formatCompactMoney(1234567, usd)).toBe('$12K')
    expect(formatCompactMoney(-1234567, usd)).toBe('\u2212$12K')

    const yen = { currency: 'JPY', locale: 'en-US' }
    expect(formatCompactMoney(123456, yen)).toBe('¥123K')
    expect(formatCompactMoney(-123456, yen)).toBe('\u2212¥123K')
  })
})

describe('the month axis labels', () => {
  it('puts the year under the first month and every January', () => {
    expect(axisMonthLabels(['2026-11', '2026-12', '2027-01', '2027-02'], 'en-US')).toEqual([
      'Nov\n2026',
      'Dec',
      'Jan\n2027',
      'Feb',
    ])
    expect(axisMonthLabels(['2026-12'], 'en-US')).toEqual(['Dec\n2026'])
    expect(axisMonthLabels([], 'en-US')).toEqual([])
  })

  it('puts every month’s year beyond six months, across a new year', () => {
    const six = ['2025-10', '2025-11', '2025-12', '2026-01', '2026-02', '2026-03']
    expect(axisMonthLabels(six, 'en-US')).toEqual([
      'Oct\n2025',
      'Nov',
      'Dec',
      'Jan\n2026',
      'Feb',
      'Mar',
    ])
    expect(axisMonthLabels([...six, '2026-04'], 'en-US')).toEqual([
      'Oct\n2025',
      'Nov\n2025',
      'Dec\n2025',
      'Jan\n2026',
      'Feb\n2026',
      'Mar\n2026',
      'Apr\n2026',
    ])
  })
})

describe('what a month and a report have to show', () => {
  it('lists the parts of a month', () => {
    expect(hasParts(month())).toBe(false)
    expect(hasParts(month({ uncategorized_minor: 0 }))).toBe(false)
    expect(hasParts(month({ uncategorized_minor: 500 }))).toBe(true)
    expect(
      hasParts(
        month({
          income_categories: [{ category_id: 1, group_id: 2, name: 'Salary', amount_minor: 0 }],
        }),
      ),
    ).toBe(true)
    expect(
      hasParts(
        month({
          spending_groups: [{ group_id: 3, name: 'Home', spent_minor: 0, categories: [] }],
        }),
      ),
    ).toBe(true)
  })

  it('is empty only when every figure is zero and no month has parts', () => {
    expect(isEmptyReport([])).toBe(true)
    expect(isEmptyReport([month(), month({ month: '2027-01' })])).toBe(true)
    expect(isEmptyReport([month({ income_minor: 1 })])).toBe(false)
    expect(isEmptyReport([month({ spending_minor: -1 })])).toBe(false)
    expect(isEmptyReport([month({ saved_minor: 1 })])).toBe(false)
    expect(isEmptyReport([month({ left_over_minor: -1 })])).toBe(false)
    expect(isEmptyReport([month({ uncategorized_minor: 1 })])).toBe(false)
  })
})
