import { describe, expect, it } from 'vitest'
import { closestLookAlike, searchPayees } from './payees'

const payees = [{ name: 'Corner Market' }, { name: 'Fake Bakery' }]

describe('searchPayees', () => {
  it('matches any part of the name, ignoring case and outer spaces', () => {
    expect(searchPayees(payees, '  BAKE ')).toEqual([{ name: 'Fake Bakery' }])
  })

  it('keeps everything for an empty search, and nothing for no match', () => {
    expect(searchPayees(payees, '')).toEqual(payees)
    expect(searchPayees(payees, 'zzz')).toEqual([])
  })
})

describe('closestLookAlike', () => {
  // By name, as the list comes; the closest look-alike is the second.
  const listed = [
    { id: 1, name: 'Maple Bakery' },
    { id: 2, name: 'Maple Cafe' },
  ]

  it('takes the closest, not the first by name', () => {
    expect(closestLookAlike([2, 1], listed)?.name).toBe('Maple Cafe')
  })

  it("passes over one that's gone", () => {
    expect(closestLookAlike([9, 1], listed)?.name).toBe('Maple Bakery')
    expect(closestLookAlike([9], listed)).toBeUndefined()
  })
})
