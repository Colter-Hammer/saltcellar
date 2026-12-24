import { useMutation, useQuery, useQueryClient } from '@tanstack/vue-query'
import { call, client } from './client'
import type { components } from './generated/schema'

export type Transfer = components['schemas']['Transfer']

/** What the household can say about a transfer: a candidate's two answers, and Unmatch. */
export type TransferDecision = 'confirm' | 'reject' | 'unmatch'

/** `GET /api/v1/transfers`: the Transfer candidates and the recent matched transfers. */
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
