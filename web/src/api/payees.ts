import { useMutation, useQueryClient } from '@tanstack/vue-query'
import { call, client } from './client'
import type { components } from './generated/schema'

export type Payee = components['schemas']['Payee']
export type ReviewMode = components['schemas']['PayeeReviewMode']

const PAYEES = ['payees']

/**
 * `PUT /api/v1/payees/{id}/review-mode`: shows the new setting at once, and reloads the payees
 * afterwards, so a refusal puts the old one back and throws an ApiError.
 */
export function useSetReviewMode() {
  const queryClient = useQueryClient()
  return useMutation({
    mutationFn: ({ id, mode }: { id: number; mode: ReviewMode }) =>
      call(
        client.PUT('/api/v1/payees/{id}/review-mode', {
          params: { path: { id } },
          body: { review_mode: mode },
        }),
      ),
    onMutate: async ({ id, mode }) => {
      await queryClient.cancelQueries({ queryKey: PAYEES })
      queryClient.setQueryData<Payee[]>(PAYEES, (payees) =>
        payees?.map((payee) => (payee.id === id ? { ...payee, review_mode: mode } : payee)),
      )
    },
    onSettled: () => queryClient.invalidateQueries({ queryKey: PAYEES }),
  })
}
