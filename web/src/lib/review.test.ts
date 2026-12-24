import { expect, it } from 'vitest'
import { reviewQueue, skipToBack } from './review'

const row = (id: number) => ({ transaction: { id } })

it('puts the skipped ones after the rest, in the order they were skipped', () => {
  const { fresh, later } = reviewQueue([row(1), row(2), row(3), row(4)], [3, 1, 9])
  expect(fresh).toEqual([row(2), row(4)])
  expect(later).toEqual([row(3), row(1)])
})

it('skipping one again moves it to the back', () => {
  expect(skipToBack([], 1)).toEqual([1])
  expect(skipToBack([1, 2], 1)).toEqual([2, 1])
})
