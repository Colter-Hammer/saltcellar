import { expect, it } from 'vitest'
import { accuracyChart, formatMonth, formatShare, nearestPoint } from './accuracy'

const month = (name: string, applied: number, changed: number) => ({
  month: name,
  applied,
  changed,
})

it('says shares to a tenth, and nothing of nothing as zero', () => {
  expect(formatShare(1, 48, 'en-US')).toBe('2.1%')
  expect(formatShare(5, 5, 'en-US')).toBe('100%')
  expect(formatShare(0, 0, 'en-US')).toBe('0%')
})

it('names a month whatever the browser’s timezone', () => {
  expect(formatMonth('2026-10', 'en-US')).toBe('Oct 2026')
})

it('spaces points by the calendar, on a scale from 90%', () => {
  const { floor, points } = accuracyChart([
    month('2026-11', 100, 0),
    month('2026-12', 100, 5),
    month('2027-03', 50, 1),
  ])
  expect(floor).toBe(90)
  expect(points.map(({ x, y, right }) => [x, Math.round(y), right])).toEqual([
    [0, 0, 100],
    [25, 50, 95],
    [100, 20, 49],
  ])
})

it('lowers the scale for a bad month, and centres an only one', () => {
  const { floor, points } = accuracyChart([month('2026-10', 4, 1)])
  expect(floor).toBe(70)
  expect(points.map(({ x }) => x)).toEqual([50])
})

it('has no points without months', () => {
  expect(accuracyChart([])).toEqual({ floor: 90, points: [] })
})

it('finds the month nearest to a press', () => {
  const { points } = accuracyChart([
    month('2026-01', 9, 0),
    month('2026-02', 9, 0),
    month('2026-05', 9, 0),
  ])
  const at = (x: number) => nearestPoint(points, x)?.month.month
  expect([at(-5), at(20), at(60), at(70)]).toEqual(['2026-01', '2026-02', '2026-02', '2026-05'])
  expect(nearestPoint([], 5)).toBeUndefined()
})
