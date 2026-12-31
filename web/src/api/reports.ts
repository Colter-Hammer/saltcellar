import { useQuery } from '@tanstack/vue-query'
import { computed, type MaybeRefOrGetter, toValue } from 'vue'
import { call, client } from './client'
import type { components } from './generated/schema'

export type SpendingReport = components['schemas']['SpendingReport']
export type CashFlowMonth = components['schemas']['CashFlowMonth']

/** `GET /api/v1/reports/spending` over `days`. Not until there are days to ask for. */
export function useSpendingReport(
  days: MaybeRefOrGetter<{ from: string; to: string } | undefined>,
) {
  return useQuery({
    queryKey: computed(() => ['reports', 'spending', toValue(days)]),
    enabled: computed(() => toValue(days) !== undefined),
    queryFn: () => {
      const asked = toValue(days) ?? { from: '', to: '' }
      return call(client.GET('/api/v1/reports/spending', { params: { query: asked } }))
    },
  })
}

/** `GET /api/v1/reports/cash-flow` over `days`. Not until there are days to ask for. */
export function useCashFlowReport(
  days: MaybeRefOrGetter<{ from: string; to: string } | undefined>,
) {
  return useQuery({
    queryKey: computed(() => ['reports', 'cash-flow', toValue(days)]),
    enabled: computed(() => toValue(days) !== undefined),
    queryFn: () => {
      const asked = toValue(days) ?? { from: '', to: '' }
      return call(client.GET('/api/v1/reports/cash-flow', { params: { query: asked } }))
    },
  })
}
