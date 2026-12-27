import { useMutation, useQuery, useQueryClient } from '@tanstack/vue-query'
import { call, client } from './client'
import type { components } from './generated/schema'
import { RULE_SUGGESTIONS } from './ruleSuggestions'

export type Rule = components['schemas']['Rule']
export type RuleCondition = components['schemas']['RuleCondition']
export type RuleAction = components['schemas']['RuleAction']
export type RuleContent = components['schemas']['RuleContent']

const RULES = ['rules']

/** `GET /api/v1/rules`: every rule in the order they're tried, disabled ones included. */
export function useRules() {
  return useQuery({
    queryKey: RULES,
    queryFn: async (): Promise<Rule[]> => (await call(client.GET('/api/v1/rules'))).rules,
  })
}

/**
 * `PUT /api/v1/rules/{id}/enabled`: shows the rule on or off at once and saves it. Changes are
 * sent one at a time, in the order made. After the last one each rule goes to what was last saved
 * and the rules reload, so an earlier answer never undoes a later change. A refusal throws an
 * ApiError.
 */
export function useSetRuleEnabled() {
  const queryClient = useQueryClient()
  const mutationKey = ['rule-enabled']
  // What the server has for each rule changed since the last reload.
  const saved = new Map<number, boolean>()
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
      if (!saved.has(id)) saved.set(id, !enabled)
      show(id, enabled)
    },
    onSuccess: (_data, { id, enabled }) => {
      saved.set(id, enabled)
    },
    onSettled: async () => {
      // This one still counts.
      if (queryClient.isMutating({ mutationKey }) > 1) return
      // The reload can fail too (the server is out of reach), so it isn't left to that.
      for (const [id, enabled] of saved) show(id, enabled)
      saved.clear()
      await queryClient.invalidateQueries({ queryKey: RULES })
    },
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

/**
 * `POST /api/v1/rules`, or `PUT /api/v1/rules/{id}` with an `id`: adds or changes a rule; resolves
 * to its id. With a `suggestion`, `POST /api/v1/rule-suggestions/{id}/accept`: adds the rule and
 * settles the suggestion, which may change its payee's review setting. The rules reload afterwards, whether it worked or not; a refusal throws an ApiError,
 * whose fields say what's wrong with it.
 */
export function useSaveRule() {
  const queryClient = useQueryClient()
  return useMutation({
    mutationFn: async ({
      id,
      suggestion,
      rule,
    }: {
      id?: number | undefined
      suggestion?: number | undefined
      rule: RuleContent
    }) => {
      if (suggestion !== undefined) {
        const path = { id: suggestion }
        const accept = client.POST('/api/v1/rule-suggestions/{id}/accept', {
          params: { path },
          body: rule,
        })
        return (await call(accept)).id
      }
      if (id === undefined) return (await call(client.POST('/api/v1/rules', { body: rule }))).id
      await call(client.PUT('/api/v1/rules/{id}', { params: { path: { id } }, body: rule }))
      return id
    },
    onSettled: (_id, _error, { suggestion }) =>
      Promise.all(
        [RULES, ...(suggestion === undefined ? [] : [RULE_SUGGESTIONS, ['payees']])].map(
          (queryKey) => queryClient.invalidateQueries({ queryKey }),
        ),
      ),
  })
}

/** `GET /api/v1/rules/{id}/past`: how many past transactions applying the rule would change. */
export async function countPastTransactions(id: number): Promise<number> {
  const path = { id }
  return (await call(client.GET('/api/v1/rules/{id}/past', { params: { path } }))).transactions
}

/**
 * `POST /api/v1/rules/{id}/past`: applies the rule to them; resolves to how many it changed. The
 * transactions reload afterwards, whether it worked or not; a refusal throws an ApiError.
 */
export function useApplyToPast() {
  const queryClient = useQueryClient()
  return useMutation({
    mutationFn: async (id: number) =>
      (
        await call(
          client.POST('/api/v1/rules/{id}/past', {
            params: { path: { id } },
            headers: { 'Content-Type': 'application/json' },
          }),
        )
      ).transactions,
    onSettled: () =>
      Promise.all(
        ['transactions', 'undecided'].map((key) =>
          queryClient.invalidateQueries({ queryKey: [key] }),
        ),
      ),
  })
}
