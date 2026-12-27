import { useMutation, useQuery, useQueryClient } from '@tanstack/vue-query'
import { computed, type MaybeRefOrGetter, toValue } from 'vue'
import { call, client } from './client'
import type { components } from './generated/schema'
import { RULE_SUGGESTIONS } from './ruleSuggestions'

export type Payee = components['schemas']['Payee']
export type ReviewMode = components['schemas']['PayeeReviewMode']

const PAYEES = ['payees']
const ALIASES = 'payee-aliases'

/**
 * `PUT /api/v1/payees/{id}/review-mode`: shows the new setting at once, puts the old one
 * back if it couldn't be saved, and reloads the payees and the suggested rules (a setting drops those
 * it makes pointless) afterwards. A refusal throws an ApiError.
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
    onSettled: () =>
      Promise.all(
        [PAYEES, RULE_SUGGESTIONS].map((queryKey) => queryClient.invalidateQueries({ queryKey })),
      ),
  })
}

/** `GET /api/v1/payees/{id}/aliases`: the spellings that land on a payee. */
export function usePayeeAliases(id: MaybeRefOrGetter<number>) {
  return useQuery({
    queryKey: computed(() => [ALIASES, toValue(id)]),
    queryFn: async (): Promise<string[]> =>
      (
        await call(
          client.GET('/api/v1/payees/{id}/aliases', { params: { path: { id: toValue(id) } } }),
        )
      ).aliases,
  })
}

/**
 * Adding and removing a payee's aliases, and merging one payee into another. Each reloads the
 * payees, aliases, rules (a merge points them at the kept payee) and transactions afterwards,
 * whether it worked or not, and throws an ApiError when it didn't: a `validation_failed` names the
 * fields.
 */
export function usePayeeEdits() {
  const queryClient = useQueryClient()
  async function edit<T>(request: Promise<T>): Promise<T> {
    try {
      return await request
    } finally {
      await Promise.all(
        [PAYEES, [ALIASES], ['rules'], ['transactions']].map((queryKey) =>
          queryClient.invalidateQueries({ queryKey }),
        ),
      )
    }
  }
  return {
    addAlias: (id: number, spelling: string) =>
      edit(
        call(
          client.POST('/api/v1/payees/{id}/aliases', {
            params: { path: { id } },
            body: { spelling },
          }),
        ),
      ),
    removeAlias: (id: number, spelling: string) =>
      edit(
        call(
          client.DELETE('/api/v1/payees/{id}/aliases', {
            params: { path: { id }, query: { spelling } },
            headers: { 'Content-Type': 'application/json' },
          }),
        ),
      ),
    /** Removes payee `id`, moving what it had to payee `into`. */
    merge: (id: number, into: number) =>
      edit(
        call(
          client.POST('/api/v1/payees/{id}/merge', { params: { path: { id } }, body: { into } }),
        ),
      ),
  }
}
