import { describe, expect, it } from 'vitest'
import { searchPayees } from './payees'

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
