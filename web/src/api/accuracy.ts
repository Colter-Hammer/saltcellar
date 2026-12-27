import { useQuery } from '@tanstack/vue-query'
import { call, client } from './client'
import type { components } from './generated/schema'

export type Accuracy = components['schemas']['Accuracy']
export type AccuracyMonth = components['schemas']['AccuracyMonth']

/**
 * `GET /api/v1/categorizer-accuracy`: how well the app categorizes. Under `transactions`, so
 * whatever changes those counts again.
 */
export function useAccuracy() {
  return useQuery({
    queryKey: ['transactions', 'categorizer-accuracy'],
    queryFn: (): Promise<Accuracy> => call(client.GET('/api/v1/categorizer-accuracy')),
  })
}
