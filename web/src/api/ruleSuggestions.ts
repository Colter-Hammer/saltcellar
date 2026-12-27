import { useMutation, useQuery, useQueryClient } from '@tanstack/vue-query'
import { call, client } from './client'
import type { components } from './generated/schema'

export type RuleSuggestion = components['schemas']['RuleSuggestion']

/**
 * The suggestions' key. Under `transactions`, so whatever decides a transaction reloads them too
 * *(agent)*.
 */
export const RULE_SUGGESTIONS = ['transactions', 'rule-suggestions']

/** `GET /api/v1/rule-suggestions`: the rules the app proposes that wait for a person. */
export function useRuleSuggestions() {
  return useQuery({
    queryKey: RULE_SUGGESTIONS,
    queryFn: async (): Promise<RuleSuggestion[]> =>
      (await call(client.GET('/api/v1/rule-suggestions'))).suggestions,
  })
}

/** Reads the suggestions last loaded, as of the call; undefined before they have been. */
export function useLoadedSuggestions(): () => RuleSuggestion[] | undefined {
  const queryClient = useQueryClient()
  return () => queryClient.getQueryData<RuleSuggestion[]>(RULE_SUGGESTIONS)
}

/**
 * `POST /api/v1/rule-suggestions/{id}/dismiss`: turns one down for good. The suggestions reload
 * afterwards, whether it worked or not; a refusal throws an ApiError.
 */
export function useDismissSuggestion() {
  const queryClient = useQueryClient()
  return useMutation({
    mutationFn: (id: number) =>
      call(
        client.POST('/api/v1/rule-suggestions/{id}/dismiss', {
          params: { path: { id } },
          headers: { 'Content-Type': 'application/json' },
        }),
      ),
    onSettled: () => queryClient.invalidateQueries({ queryKey: RULE_SUGGESTIONS }),
  })
}
