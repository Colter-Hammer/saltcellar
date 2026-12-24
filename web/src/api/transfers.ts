import { useMutation, useQuery, useQueryClient } from '@tanstack/vue-query'
import { call, client } from './client'
import type { components } from './generated/schema'

export type Transfer = components['schemas']['Transfer']
export type LoneLeg = components['schemas']['LoneLeg']

/** What the household can say about a transfer: a candidate's two answers, and Unmatch. */
export type TransferDecision = 'confirm' | 'reject' | 'unmatch'

/** `GET /api/v1/transfers`: the Transfer candidates, the lone legs and the recent transfers. */
export function useTransfers() {
  return useQuery({
    // Under `transactions`, so whatever reloads those reloads this too *(agent)*.
    queryKey: ['transactions', 'transfers'],
    queryFn: () => call(client.GET('/api/v1/transfers')),
  })
}

/**
 * Confirms or rejects a Transfer candidate, or unmatches a matched transfer. The lists, Review and
 * its badge reload afterwards, whether it worked or not; a refusal throws an ApiError.
 */
export function useDecideTransfer() {
  const queryClient = useQueryClient()
  return useMutation({
    mutationFn: ({ id, decision }: { id: number; decision: TransferDecision }) => {
      const options = {
        params: { path: { id } },
        headers: { 'Content-Type': 'application/json' },
      }
      switch (decision) {
        case 'confirm':
          return call(client.POST('/api/v1/transfers/{id}/confirm', options))
        case 'reject':
          return call(client.POST('/api/v1/transfers/{id}/reject', options))
        case 'unmatch':
          return call(client.POST('/api/v1/transfers/{id}/unmatch', options))
      }
    },
    onSettled: () => queryClient.invalidateQueries({ queryKey: ['transactions'] }),
  })
}

/**
 * `PUT /api/v1/transactions/{id}/transfer`: makes a transaction with no category a transfer with
 * another account; resolves to it. The lists, details and undecided groups reload afterwards,
 * whether it worked or not; a refusal throws an ApiError.
 */
export function useMakeTransfer() {
  const queryClient = useQueryClient()
  return useMutation({
    mutationFn: ({ id, accountId }: { id: number; accountId: number }) =>
      call(
        client.PUT('/api/v1/transactions/{id}/transfer', {
          params: { path: { id } },
          body: { account_id: accountId },
        }),
      ),
    onSettled: () =>
      Promise.all(
        ['transactions', 'undecided'].map((key) =>
          queryClient.invalidateQueries({ queryKey: [key] }),
        ),
      ),
  })
}
