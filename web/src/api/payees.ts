import { useMutation, useQueryClient } from '@tanstack/vue-query'
import { call, client } from './client'
import type { components } from './generated/schema'

export type Payee = components['schemas']['Payee']
export type ReviewMode = components['schemas']['PayeeReviewMode']

const PAYEES = ['payees']

/**
 * `PUT /api/v1/payees/{id}/review-mode`: shows the new setting at once, puts the old one
 * back if it couldn't be saved, and reloads the payees afterwards. A refusal throws an ApiError.
 */
export function useSetReviewMode() {
  const queryClient = useQueryClient()
  function show(id: number, mode: ReviewMode) {
    queryClient.setQueryData<Payee[]>(PAYEES, (payees) =>
      payees?.map((payee) => (payee.id === id ? { ...payee, review_mode: mode } : payee)),
    )
  }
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
      const payees = queryClient.getQueryData<Payee[]>(PAYEES)
      const before = payees?.find((payee) => payee.id === id)?.review_mode
      show(id, mode)
      return { before }
    },
    // The reload can fail too (the server is out of reach), so it isn't left to that.
    onError: (_error, { id }, shown) => {
      if (shown?.before !== undefined) show(id, shown.before)
    },
    onSettled: () => queryClient.invalidateQueries({ queryKey: PAYEES }),
  })
}
