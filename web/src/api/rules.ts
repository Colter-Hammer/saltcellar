import { useMutation, useQuery, useQueryClient } from '@tanstack/vue-query'
import { call, client } from './client'
import type { components } from './generated/schema'

export type Rule = components['schemas']['Rule']
export type RuleCondition = components['schemas']['RuleCondition']
export type RuleAction = components['schemas']['RuleAction']

const RULES = ['rules']

/** `GET /api/v1/rules`: every rule in the order they're tried, disabled ones included. */
export function useRules() {
  return useQuery({
    queryKey: RULES,
    queryFn: async (): Promise<Rule[]> => (await call(client.GET('/api/v1/rules'))).rules,
  })
}

/**
 * `PUT /api/v1/rules/{id}/enabled`: shows the rule on or off at once, puts it back if it couldn't
 * be saved, and reloads the rules afterwards. Changes are sent one at a time, in the order made,
 * and only the last one reloads, so an earlier answer never undoes a later change. A refusal throws
 * an ApiError.
 */
export function useSetRuleEnabled() {
  const queryClient = useQueryClient()
  const mutationKey = ['rule-enabled']
  function show(id: number, enabled: boolean) {
    queryClient.setQueryData<Rule[]>(RULES, (rules) =>
      rules?.map((rule) => (rule.id === id ? { ...rule, enabled } : rule)),
    )
  }
  return useMutation({
    mutationKey,
    scope: { id: 'rule-enabled' },
    mutationFn: ({ id, enabled }: { id: number; enabled: boolean }) =>
      call(
        client.PUT('/api/v1/rules/{id}/enabled', { params: { path: { id } }, body: { enabled } }),
      ),
    onMutate: async ({ id, enabled }) => {
      await queryClient.cancelQueries({ queryKey: RULES })
      show(id, enabled)
    },
    // The reload can fail too (the server is out of reach), so it isn't left to that.
    onError: (_error, { id, enabled }) => {
      show(id, !enabled)
    },
    onSettled: () =>
      queryClient.isMutating({ mutationKey }) === 1
        ? queryClient.invalidateQueries({ queryKey: RULES })
        : undefined,
  })
}

/**
 * `DELETE /api/v1/rules/{id}`: deletes a rule. The rules reload afterwards, whether it worked or
 * not; a refusal throws an ApiError.
 */
export function useDeleteRule() {
  const queryClient = useQueryClient()
  return useMutation({
    mutationFn: (id: number) =>
      call(
        client.DELETE('/api/v1/rules/{id}', {
          params: { path: { id } },
          // Every mutating request is JSON, body or not (docs/spec/foundations.md#http-api).
          headers: { 'Content-Type': 'application/json' },
        }),
      ),
    onSettled: () => queryClient.invalidateQueries({ queryKey: RULES }),
  })
}
