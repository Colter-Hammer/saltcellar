// Budgets (docs/spec/m4-budgets-reports.md#budgets) as the setup form and Settings › Budgets read
// them: months, windows, targets and the group cap, and the form's fields read into what the API
// takes. Months are `YYYY-MM`. The window, target and cap rules mirror `domain::budgets` and
// `db::budgets`, which stay the authority: these only show what a save would do before it's made.
// Nothing here talks to the server.
import type { Budget, BudgetChange, BudgetScope, NewBudget } from '@/api/budgets'
import type { Formatting } from '@/lib/format'
import { formatMoney, parseMoney } from '@/lib/format'

/** What a budget is for. */
export interface Subject {
  kind: 'group' | 'category'
  id: number
}

/** What the setup form opens for: a new budget, one budget, or a group or category. */
export type BudgetFor = { kind: 'new' } | { kind: 'budget'; id: number } | Subject

export function subjectOf(budget: Pick<Budget, 'category_id' | 'group_id'>): Subject {
  return budget.category_id == null
    ? { kind: 'group', id: budget.group_id }
    : { kind: 'category', id: budget.category_id }
}

function sameSubject(a: Subject, b: Subject): boolean {
  return a.kind === b.kind && a.id === b.id
}

/** `month` as a count of months, for arithmetic. */
function ordinal(month: string): number {
  return Number(month.slice(0, 4)) * 12 + Number(month.slice(5, 7)) - 1
}

export function addMonths(month: string, count: number): string {
  const total = ordinal(month) + count
  const year = String(Math.floor(total / 12)).padStart(4, '0')
  return `${year}-${String((total % 12) + 1).padStart(2, '0')}`
}

/** The last day of `month`, `YYYY-MM-DD`. */
export function lastDay(month: string): string {
  const day = new Date(Date.UTC(Number(month.slice(0, 4)), Number(month.slice(5, 7)), 0))
  return `${month}-${String(day.getUTCDate())}`
}

/** How many months `to` is after `from`. */
export function monthsBetween(from: string, to: string): number {
  return ordinal(to) - ordinal(from)
}

/** `Feb 2027`. */
export function formatMonth(month: string, locale: string): string {
  return monthFormat(locale).format(instant(month))
}

/** A window's months: `Feb 2027`, or `Feb – Apr 2027` in the locale's way. */
export function formatWindow(window: MonthWindow, locale: string): string {
  return monthFormat(locale).formatRange(instant(window.first), instant(window.last))
}

function monthFormat(locale: string) {
  return new Intl.DateTimeFormat(locale, { month: 'short', year: 'numeric', timeZone: 'UTC' })
}

/** The first of the month, in UTC, so the browser's timezone can't move it. */
function instant(month: string): Date {
  return new Date(Date.UTC(Number(month.slice(0, 4)), Number(month.slice(5, 7)) - 1, 1))
}

/** When a budget's windows fall. */
export interface Schedule {
  start_month: string
  period_months: number
  repeats: boolean
}

/** Whole months, both ends included. */
export interface MonthWindow {
  first: string
  last: string
}

/** The window `month` falls in; `null` before the first one or after a one-time budget's. */
export function windowAt(schedule: Schedule, month: string): MonthWindow | null {
  const since = monthsBetween(schedule.start_month, month)
  if (since < 0) return null
  const index = Math.floor(since / schedule.period_months)
  if (index > 0 && !schedule.repeats) return null
  return nth(schedule, index)
}

/** The first window and, if it repeats, the two after it. */
export function firstWindows(schedule: Schedule): MonthWindow[] {
  return Array.from({ length: schedule.repeats ? 3 : 1 }, (_, index) => nth(schedule, index))
}

export function periodText({ period_months, repeats }: Omit<Schedule, 'start_month'>): string {
  const length = period_months === 1 ? 'Monthly' : `Every ${String(period_months)} months`
  if (repeats) return length
  return period_months === 1 ? 'One month, once' : `${String(period_months)} months, once`
}

/** The target of the window starting at `first`: its own if it has one, else the latest before. */
export function targetAt(budget: Budget, first: string): number | null {
  const own = budget.overrides.find((o) => o.window_start === first)
  // Oldest first, so the last of those not after it is the latest.
  const latest = budget.targets.filter((t) => t.window_start <= first).at(-1)
  return (own ?? latest)?.target_minor ?? null
}

/** The window the form opens on: `month`'s, else the first, to come or gone by. */
export function openingWindow(schedule: Schedule, month: string): MonthWindow {
  // Outside its windows, a budget either hasn't started or was one-time: the first is the one.
  return windowAt(schedule, month) ?? nth(schedule, 0)
}

/** The window `index` periods after the first. */
function nth({ start_month, period_months }: Schedule, index: number): MonthWindow {
  const first = addMonths(start_month, index * period_months)
  return { first, last: addMonths(first, period_months - 1) }
}

/** A budget as Settings lists it. */
export interface Standing {
  window: MonthWindow
  target: number | null
  when: 'now' | 'later' | 'ended'
}

/** Where `budget` stands in `month`: its window then, the one to come, or the one that ended. */
export function standing(budget: Budget, month: string): Standing {
  const window = openingWindow(budget, month)
  const when = month < window.first ? 'later' : month > window.last ? 'ended' : 'now'
  return { window, target: targetAt(budget, window.first), when }
}

/**
 * The windows an amount can be changed for: a year back to two ahead of `month`'s, and `opened`
 * wherever it is.
 */
export function windowChoices(budget: Budget, month: string, opened: string): MonthWindow[] {
  if (!budget.repeats) return [nth(budget, 0)]
  const period = budget.period_months
  const index = (of: string) =>
    Math.max(0, Math.floor(monthsBetween(budget.start_month, of) / period))
  const now = index(month)
  const indexes = new Set([index(opened)])
  const to = now + Math.ceil(24 / period)
  for (let i = Math.max(0, now - Math.ceil(12 / period)); i <= to; i += 1) indexes.add(i)
  return [...indexes].sort((a, b) => a - b).map((i) => nth(budget, i))
}

/**
 * The budget to change when the form is opened for `subject` in `month`: the active one with a
 * window then, else the next one to start. None means a new budget.
 */
export function budgetFor(budgets: Budget[], subject: Subject, month: string): Budget | undefined {
  const active = budgets.filter(
    (b) => b.archived_month == null && sameSubject(subjectOf(b), subject),
  )
  return (
    active.find((b) => windowAt(b, month) !== null) ??
    active
      .filter((b) => b.start_month > month)
      .sort((a, b) => a.start_month.localeCompare(b.start_month))[0]
  )
}

/** A save not made yet, as it bears on the cap. */
export interface Draft {
  subject: Subject
  /** The group it's in, or is. */
  groupId: number
  periodMonths: number
  /** `null` while the amount can't be read. */
  target: number | null
}

export interface Cap {
  /** The group's monthly target; `null` without a monthly group budget. */
  cap: number | null
  /** The group's monthly category targets, those that count toward the cap. */
  limits: { categoryId: number; target: number }[]
  total: number
  over: boolean
}

/**
 * The group's cap against its category limits in `month`, with `draft` in place of what it would
 * replace. Removed budgets and those over several months don't count.
 */
export function capAt(budgets: Budget[], groupId: number, month: string, draft?: Draft): Cap {
  // One per group or category: the newest with a window then, as budgets come oldest first.
  const targets = new Map<string, { subject: Subject; period: number; target: number }>()
  const put = (subject: Subject, period: number, target: number) => {
    targets.set(`${subject.kind}:${String(subject.id)}`, { subject, period, target })
  }
  for (const budget of budgets) {
    if (budget.archived_month != null || budget.group_id !== groupId) continue
    const window = windowAt(budget, month)
    if (window === null) continue
    const target = targetAt(budget, window.first)
    if (target !== null) put(subjectOf(budget), budget.period_months, target)
  }
  if (draft?.groupId === groupId && draft.target !== null) {
    put(draft.subject, draft.periodMonths, draft.target)
  }
  const monthly = [...targets.values()].filter((t) => t.period === 1)
  const cap = monthly.find((t) => t.subject.kind === 'group')?.target ?? null
  const limits = monthly
    .filter((t) => t.subject.kind === 'category')
    .map((t) => ({ categoryId: t.subject.id, target: t.target }))
  const total = limits.reduce((sum, limit) => sum + limit.target, 0)
  return { cap, limits, total, over: cap !== null && total > cap }
}

/** What the server's cap warning says, for the screen that saved. */
export function capWarningText(
  warning: { month: string; group_target_minor: number; categories_target_minor: number },
  group: string,
  formatting: Pick<Formatting, 'currency' | 'locale'>,
): string {
  return (
    `${group}'s category limits add up to ` +
    `${formatMoney(warning.categories_target_minor, formatting)}, more than its ` +
    `${formatMoney(warning.group_target_minor, formatting)} cap, ` +
    `in ${formatMonth(warning.month, formatting.locale)}.`
  )
}

/** The form's fields as typed. */
export interface BudgetFields {
  /** `group:3` or `category:7`; empty while none is chosen. */
  subject: string
  amount: string
  period: 'monthly' | 'months'
  /** The N of "every N months". */
  months: string
  startMonth: string
  repeats: boolean
}

export function subjectValue(subject: Subject): string {
  return `${subject.kind}:${String(subject.id)}`
}

export function readSubject(value: string): Subject | null {
  const match = /^(group|category):(\d+)$/.exec(value)
  if (!match) return null
  return { kind: match[1] as Subject['kind'], id: Number(match[2]) }
}

/** The longest period the form offers *(agent)*. */
const MAX_PERIOD_MONTHS = 120

/** The period as typed, in months; `null` if it isn't one. */
export function periodOf(fields: Pick<BudgetFields, 'period' | 'months'>): number | null {
  if (fields.period === 'monthly') return 1
  const months = Number(fields.months.trim())
  return Number.isInteger(months) && months >= 2 && months <= MAX_PERIOD_MONTHS ? months : null
}

/** The errors by the API's field names, so the server's own land in the same places. */
export type BudgetErrors = Partial<Record<keyof NewBudget | keyof BudgetChange, string | undefined>>

function readAmount(
  text: string,
  formatting: Pick<Formatting, 'currency' | 'locale'>,
): { minor: number } | { error: string } {
  const minor = parseMoney(text, formatting)
  return minor === null || minor < 0
    ? { error: `Enter zero or more, like ${formatMoney(1250, formatting)}.` }
    : { minor }
}

/** The fields of a new budget read into what the API takes, or what's wrong with them. */
export function readNew(
  fields: BudgetFields,
  formatting: Pick<Formatting, 'currency' | 'locale'>,
): { budget: NewBudget } | { errors: BudgetErrors } {
  const errors: BudgetErrors = {}
  const subject = readSubject(fields.subject)
  if (subject === null) errors.category_id = 'Choose a group or a category.'
  const amount = readAmount(fields.amount, formatting)
  if ('error' in amount) errors.target_minor = amount.error
  const period = periodOf(fields)
  if (period === null) {
    errors.period_months = `Enter 2 to ${String(MAX_PERIOD_MONTHS)} months, or pick Monthly.`
  }
  if (subject === null || 'error' in amount || period === null) return { errors }
  return {
    budget: {
      ...(subject.kind === 'group' ? { group_id: subject.id } : { category_id: subject.id }),
      target_minor: amount.minor,
      period_months: period,
      start_month: fields.startMonth,
      repeats: fields.repeats,
    },
  }
}

/** A change of amount read into what the API takes, or what's wrong with it. */
export function readChange(
  fields: { amount: string; scope: BudgetScope | ''; windowStart: string },
  formatting: Pick<Formatting, 'currency' | 'locale'>,
): { change: BudgetChange } | { errors: BudgetErrors } {
  const errors: BudgetErrors = {}
  const amount = readAmount(fields.amount, formatting)
  if ('error' in amount) errors.target_minor = amount.error
  if (fields.scope === '') errors.applies_to = 'Choose which windows the amount is for.'
  if ('error' in amount || fields.scope === '') return { errors }
  return {
    change: {
      applies_to: fields.scope,
      window_start: fields.windowStart,
      target_minor: amount.minor,
    },
  }
}
