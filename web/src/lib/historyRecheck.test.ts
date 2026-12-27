import { describe, expect, it } from 'vitest'
import type { RecheckPayee } from '@/api/historyRecheck'
import { decidedWords, otherwiseWords } from './historyRecheck'

const payee = (categorized_rows: number, flagged: number): RecheckPayee => ({
  payee_id: 1,
  payee: 'Demo Station',
  usual_category_id: 11,
  usual_rows: 47,
  categorized_rows,
  flagged: Array.from({ length: flagged }, (_, id) => ({
    id,
    date: '2026-01-05',
    amount_minor: -500,
    category_id: 12,
  })),
})

describe('otherwiseWords', () => {
  it('counts the ones in other categories, and how many are left to check when fewer', () => {
    expect(otherwiseWords(payee(49, 2))).toBe('2 are labelled otherwise.')
    expect(otherwiseWords(payee(48, 1))).toBe('1 is labelled otherwise.')
    expect(otherwiseWords(payee(50, 1))).toBe('3 are labelled otherwise, 1 to check.')
  })
})

describe('decidedWords', () => {
  it('says what was fixed or kept', () => {
    expect(decidedWords('fix', 'Demo Station', 2, 'Gas')).toBe(
      'Demo Station: 2 transactions fixed to Gas.',
    )
    expect(decidedWords('keep', 'Demo Station', 1, 'Gas')).toBe(
      'Demo Station: 1 transaction kept as it is.',
    )
    expect(decidedWords('keep', 'Demo Station', 2, 'Gas')).toBe(
      'Demo Station: 2 transactions kept as they are.',
    )
  })
})
