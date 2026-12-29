// The period every report is over (docs/spec/m4-budgets-reports.md#reports), kept in the address:
// a named one, or a custom first and last day. Days are `YYYY-MM-DD`; "today" is given in the
// household's timezone. Nothing here talks to the server.
import { addMonths, lastDay } from '@/lib/budgets'

export const PERIODS = [
  { id: 'this_month', label: 'This month' },
  { id: 'last_month', label: 'Last month' },
  { id: 'last_3_months', label: 'Last 3 months' },
  { id: 'last_6_months', label: 'Last 6 months' },
  { id: 'last_12_months', label: 'Last 12 months' },
  { id: 'this_year', label: 'This year' },
  { id: 'custom', label: 'Custom' },
] as const

export type PeriodId = (typeof PERIODS)[number]['id']

/** A period as picked. `from` and `to` are a custom one's, as far as they're filled in. */
export interface PeriodChoice {
  period: PeriodId
  from?: string
  to?: string
}

export interface DayRange {
  from: string
  to: string
}

/** A day the API takes: years 1000 to 9999, and on the calendar. */
export function isDay(value: unknown): value is string {
  if (typeof value !== 'string' || !/^[1-9]\d{3}-\d{2}-\d{2}$/.test(value)) return false
  const instant = new Date(`${value}T00:00:00Z`)
  return !Number.isNaN(instant.getTime()) && instant.toISOString().startsWith(value)
}

/** The period an address names; `fallback` when it names none. */
export function readPeriod(
  query: Record<string, unknown>,
  fallback: PeriodId = 'this_month',
): PeriodChoice {
  const period = PERIODS.find(({ id }) => id === query.period)?.id ?? fallback
  if (period !== 'custom') return { period }
  return {
    period,
    ...(isDay(query.from) && { from: query.from }),
    ...(isDay(query.to) && { to: query.to }),
  }
}

/** What the address says for `choice`: nothing for `fallback`, the report's default. */
export function periodQuery(
  { period, from, to }: PeriodChoice,
  fallback: PeriodId = 'this_month',
): Record<string, string> {
  if (period === 'custom') return { period, ...(from && { from }), ...(to && { to }) }
  return period === fallback ? {} : { period }
}

/**
 * The days `choice` covers on `today`, both included; `undefined` for a custom one not filled in,
 * or the wrong way round. A named period is whole months: "Last N months" is this month and the
 * N − 1 before it, and "This year" runs from January to the end of this month *(agent)*.
 */
export function periodDays(choice: PeriodChoice, today: string): DayRange | undefined {
  const month = today.slice(0, 7)
  const months = (first: string, last: string) => ({ from: `${first}-01`, to: lastDay(last) })
  switch (choice.period) {
    case 'this_month':
      return months(month, month)
    case 'last_month':
      return months(addMonths(month, -1), addMonths(month, -1))
    case 'last_3_months':
      return months(addMonths(month, -2), month)
    case 'last_6_months':
      return months(addMonths(month, -5), month)
    case 'last_12_months':
      return months(addMonths(month, -11), month)
    case 'this_year':
      return months(`${month.slice(0, 4)}-01`, month)
    case 'custom': {
      const { from, to } = choice
      return from !== undefined && to !== undefined && from <= to ? { from, to } : undefined
    }
  }
}
