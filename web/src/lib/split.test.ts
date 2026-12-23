import { describe, expect, it } from 'vitest'
import type { Transaction } from '@/api/transactions'
import {
  inDirection,
  readSplit,
  restAmount,
  splitEntriesOf,
  splitFieldsOf,
  splitRemaining,
} from './split'

const usd = { currency: 'USD', locale: 'en-US' }

function split(amount: number, lines: [number, number][]): Transaction {
  return {
    id: 7,
    date: '2026-01-05',
    amount_minor: amount,
    status: 'posted',
    payee: 'Corner Market',
    raw_description: 'CORNER MKT 01',
    account_id: 1,
    account: 'Checking',
    category_id: null,
    category: null,
    split: true,
    split_categories: lines.length,
    transfer_account: null,
    transfer_account_id: null,
    tags: [],
    manual: false,
    sync_flag: 'amount_changed_split',
    memo: null,
    splits: lines.map(([category, minor]) => ({
      category_id: category,
      category: `Category ${String(category)}`,
      amount_minor: minor,
      memo: null,
    })),
    source: 'provider',
    categorization_reason: null,
    import_batch: null,
    undecided: false,
    excluded: false,
    flagged_against: null,
  }
}

describe('the split sheet', () => {
  it('types amounts in the transaction’s direction, a line going the other way with a minus', () => {
    const fields = splitFieldsOf(
      split(-3500, [
        [1, -4000],
        [2, 500],
      ]),
      usd,
    )
    expect(fields).toEqual([
      { category: '1', amount: '40.00', memo: '' },
      { category: '2', amount: '-5.00', memo: '' },
    ])
  })

  it('shows what is left and reads lines that add up', () => {
    const lines = [
      { category: '1', amount: '30', memo: '' },
      { category: '2', amount: '18.00', memo: ' snacks ' },
    ]
    expect(splitRemaining(lines, -5000, usd)).toBe(-200)
    expect(readSplit(lines, -5000, usd)).toBe('The lines must add up to the amount.')
    expect(readSplit(lines, -4800, usd)).toEqual([
      { category_id: 1, amount_minor: -3000 },
      { category_id: 2, amount_minor: -1800, memo: 'snacks' },
    ])
    expect(splitRemaining(lines, 4800, usd)).toBe(0)
  })

  it('needs a category and an amount on every line, and a line', () => {
    expect(readSplit([{ category: '', amount: '1', memo: '' }], -100, usd)).toBe(
      'Choose a category for every line.',
    )
    expect(readSplit([{ category: '1', amount: 'x', memo: '' }], -100, usd)).toBe(
      'Type an amount for every line.',
    )
    expect(readSplit([{ category: '1', amount: '0', memo: '' }], -100, usd)).toBe(
      'Give every line an amount other than zero.',
    )
    expect(readSplit([], -100, usd)).toBe('Add a line.')
  })

  it('starts a row that isn’t split with two lines, the first in its category', () => {
    const row = { ...split(-3500, []), split: false }
    const blank = { category: '', amount: '', memo: '' }
    expect(splitFieldsOf(row, usd)).toEqual([blank, blank])
    expect(splitFieldsOf({ ...row, category_id: 4 }, usd)).toEqual([
      { ...blank, category: '4' },
      blank,
    ])
  })

  it('turns an amount the way it is typed, never a minus zero', () => {
    expect(inDirection(-4820, -4820)).toBe(4820)
    expect(inDirection(180, -4820)).toBe(-180)
    expect(inDirection(180, 0)).toBe(180)
    expect(inDirection(0, -4820)).toBe(0)
  })

  it('gives a line the rest, whatever it had, to the cent', () => {
    const first = { category: '1', amount: '3.33', memo: '' }
    const second = { category: '2', amount: '3.33', memo: '' }
    const third = { category: '3', amount: 'x', memo: '' }
    const lines = [first, second, third]
    expect(restAmount(third, lines, -1000, usd)).toBe('3.34')
    expect(restAmount(third, lines, 1000, usd)).toBe('3.34')
    // The others are over: the rest goes the other way.
    expect(restAmount(third, lines, -500, usd)).toBe('-1.66')
    third.amount = restAmount(third, lines, -1000, usd)
    expect(splitRemaining(lines, -1000, usd)).toBe(0)
    expect(restAmount(first, lines, -1000, usd)).toBe('3.33')
    expect(restAmount(third, lines, -1000, { currency: 'EUR', locale: 'de-DE' })).toBe('10,00')
  })

  it('reads a split back as the API takes it', () => {
    expect(
      splitEntriesOf(
        split(-300, [
          [1, -200],
          [2, -100],
        ]),
      ),
    ).toEqual([
      { category_id: 1, amount_minor: -200, memo: null },
      { category_id: 2, amount_minor: -100, memo: null },
    ])
  })
})
