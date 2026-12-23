import { describe, expect, it } from 'vitest'
import { flagBadge } from './syncFlags'

describe('flagBadge', () => {
  it('names each flag', () => {
    expect(flagBadge('possible_duplicate')).toBe('Duplicate?')
    expect(flagBadge('possible_manual_match')).toBe('Manual match?')
    expect(flagBadge('not_seen_at_bank')).toBe('Not at bank')
    expect(flagBadge('amount_changed_split')).toBe('Fix split')
  })
})
