import { describe, expect, it } from 'vitest'
import { todayIn } from './manual'
import { PERIODS, periodDays, periodQuery, readPeriod } from './period'

/** Each named period's days on the household's today at `instant` in `zone`. */
function daysAt(instant: string, zone: string) {
  const today = todayIn(zone, new Date(instant))
  return Object.fromEntries(
    PERIODS.filter(({ id }) => id !== 'custom').map(({ id }) => {
      const days = periodDays({ period: id }, today)
      return [id, `${days?.from ?? ''} ${days?.to ?? ''}`]
    }),
  )
}

describe('the days of a period', () => {
  it('are the old year’s while the household is still in it', () => {
    // Already 2027 in UTC.
    expect(daysAt('2027-01-01T03:00:00Z', 'America/Chicago')).toEqual({
      this_month: '2026-12-01 2026-12-31',
      last_month: '2026-11-01 2026-11-30',
      last_3_months: '2026-10-01 2026-12-31',
      last_6_months: '2026-07-01 2026-12-31',
      last_12_months: '2026-01-01 2026-12-31',
      this_year: '2026-01-01 2026-12-31',
    })
  })

  it('are the new year’s once the household is in it', () => {
    // Still 2026 in UTC.
    expect(daysAt('2026-12-31T12:00:00Z', 'Pacific/Auckland')).toEqual({
      this_month: '2027-01-01 2027-01-31',
      last_month: '2026-12-01 2026-12-31',
      last_3_months: '2026-11-01 2027-01-31',
      last_6_months: '2026-08-01 2027-01-31',
      last_12_months: '2026-02-01 2027-01-31',
      this_year: '2027-01-01 2027-01-31',
    })
  })

  it('turn over at a month’s end, leap February included', () => {
    expect(daysAt('2028-03-01T05:30:00Z', 'America/Chicago')).toMatchObject({
      this_month: '2028-02-01 2028-02-29',
      last_month: '2028-01-01 2028-01-31',
      last_3_months: '2027-12-01 2028-02-29',
    })
    expect(daysAt('2028-03-01T06:30:00Z', 'America/Chicago')).toMatchObject({
      this_month: '2028-03-01 2028-03-31',
      last_month: '2028-02-01 2028-02-29',
      this_year: '2028-01-01 2028-03-31',
    })
  })

  it('are a custom period’s own, once both are filled in and in order', () => {
    const today = '2026-12-28'
    const custom = (from?: string, to?: string) =>
      periodDays({ period: 'custom', ...(from && { from }), ...(to && { to }) }, today)
    expect(custom('2026-03-05', '2026-03-05')).toEqual({ from: '2026-03-05', to: '2026-03-05' })
    expect(custom('2026-03-06', '2026-03-05')).toBeUndefined()
    expect(custom('2026-03-06')).toBeUndefined()
    expect(custom(undefined, '2026-03-05')).toBeUndefined()
  })
})

describe('the period in the address', () => {
  it('is left out for the report’s default', () => {
    expect(periodQuery({ period: 'this_month' })).toEqual({})
    expect(periodQuery({ period: 'last_12_months' }, 'last_12_months')).toEqual({})
    expect(periodQuery({ period: 'this_month' }, 'last_12_months')).toEqual({
      period: 'this_month',
    })
    expect(periodQuery({ period: 'custom', from: '2026-01-02', to: '2026-02-03' })).toEqual({
      period: 'custom',
      from: '2026-01-02',
      to: '2026-02-03',
    })
    expect(periodQuery({ period: 'custom' })).toEqual({ period: 'custom' })
  })

  it('is read back, and anything else is the default', () => {
    expect(readPeriod({})).toEqual({ period: 'this_month' })
    expect(readPeriod({ period: 'soon' }, 'last_12_months')).toEqual({ period: 'last_12_months' })
    expect(readPeriod({ period: 'this_year', from: '2026-01-01' })).toEqual({
      period: 'this_year',
    })
    expect(readPeriod({ period: 'custom', from: '2026-02-28', to: '2026-02-30' })).toEqual({
      period: 'custom',
      from: '2026-02-28',
    })
    expect(readPeriod({ period: 'custom', from: '0002-01-01', to: '2026-13-01' })).toEqual({
      period: 'custom',
    })
    expect(readPeriod({ period: 'custom', to: '2026-03-01' })).toEqual({
      period: 'custom',
      to: '2026-03-01',
    })
  })
})
