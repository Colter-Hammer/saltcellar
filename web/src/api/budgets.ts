import { useMutation, useQuery, useQueryClient } from '@tanstack/vue-query'
import { call, client } from './client'
import type { components } from './generated/schema'

export type Budget = components['schemas']['Budget']
export type NewBudget = components['schemas']['NewBudget']
export type BudgetChange = components['schemas']['BudgetChange']
export type BudgetScope = components['schemas']['BudgetScope']
export type SavedBudget = components['schemas']['SavedBudget']

/** Every budget query's key starts with this, so a change reloads them all. */
const BUDGETS = ['budgets']

/** `GET /api/v1/budgets`: every budget, and where it stands in the current month. */
export function useBudgets() {
  return useQuery({
    queryKey: BUDGETS,
    queryFn: () => call(client.GET('/api/v1/budgets')),
  })
}

/**
 * Every change to the budgets. Each one reloads them afterwards, whether it worked or not, and
 * throws an ApiError when it didn't.
 */
export function useBudgetEdits() {
  const queryClient = useQueryClient()
  const reload = () => queryClient.invalidateQueries({ queryKey: BUDGETS })
  const add = useMutation({
    mutationFn: (body: NewBudget) => call(client.POST('/api/v1/budgets', { body })),
    onSettled: reload,
  })
  const change = useMutation({
    mutationFn: ({ id, body }: { id: number; body: BudgetChange }) =>
      call(client.PUT('/api/v1/budgets/{id}', { params: { path: { id } }, body })),
    onSettled: reload,
  })
  const remove = useMutation({
    mutationFn: (id: number) =>
      call(
        client.DELETE('/api/v1/budgets/{id}', {
          params: { path: { id } },
          // Every mutating request is JSON, body or not (docs/spec/foundations.md#http-api).
          headers: { 'Content-Type': 'application/json' },
        }),
      ),
    onSettled: reload,
  })
  return { add, change, remove }
}
