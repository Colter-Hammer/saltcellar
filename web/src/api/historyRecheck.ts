import { useMutation, useQuery, useQueryClient } from '@tanstack/vue-query'
import { computed, type MaybeRefOrGetter, toValue } from 'vue'
import { call, client } from './client'
import type { components } from './generated/schema'

export type RecheckPayee = components['schemas']['RecheckPayee']
export type RecheckRow = components['schemas']['RecheckRow']

/**
 * `GET /api/v1/history-recheck`, while `enabled`: the payees with likely slips, worked out anew.
 * Under `transactions`, so whatever changes those re-checks too *(agent)*.
 */
export function useHistoryRecheck(enabled: MaybeRefOrGetter<boolean> = true) {
  return useQuery({
    queryKey: ['transactions', 'history-recheck'],
    enabled: computed(() => toValue(enabled)),
    queryFn: async (): Promise<RecheckPayee[]> =>
      (await call(client.GET('/api/v1/history-recheck'))).payees,
  })
}

/** What a person decides on slips: `fix` moves them to the payee's usual category. */
export type SlipDecision = 'fix' | 'keep'

/**
 * `POST /api/v1/history-recheck/fix` or `/keep`, on `rows` of `payee` as they're listed: all or
 * none. The transactions and the re-check reload afterwards, whether it worked or not; a refusal
 * throws an ApiError.
 */
export function useDecideSlips() {
  const queryClient = useQueryClient()
  return useMutation({
    mutationFn: ({
      decision,
      payee,
      rows,
    }: {
      decision: SlipDecision
      payee: RecheckPayee
      rows: readonly RecheckRow[]
    }) => {
      const seen = rows.map(({ id, category_id }) => ({ id, category_id }))
      return decision === 'fix'
        ? call(
            client.POST('/api/v1/history-recheck/fix', {
              body: { category_id: payee.usual_category_id, rows: seen },
            }),
          )
        : call(client.POST('/api/v1/history-recheck/keep', { body: { rows: seen } }))
    },
    onSettled: () => queryClient.invalidateQueries({ queryKey: ['transactions'] }),
  })
}
