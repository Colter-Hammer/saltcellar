import { useInfiniteQuery, useMutation, useQuery, useQueryClient } from '@tanstack/vue-query'
import { call, client } from './client'
import type { components } from './generated/schema'

export type ReviewItem = components['schemas']['ReviewItem']

// Under `transactions`, so whatever reloads those reloads Review and its badge too *(agent)*.
const REVIEW = ['transactions', 'review']

/**
 * `GET /api/v1/review/count`: how many transactions wait in Review. The navigation's badge asks it
 * on every screen, so a lost session isn't sent to the log-in page by this call alone *(agent)*.
 */
export function useReviewCount() {
  return useQuery({
    queryKey: [...REVIEW, 'count'],
    queryFn: async (): Promise<number> =>
      (await call(client.GET('/api/v1/review/count'), { quiet: true })).count,
  })
}

/** `GET /api/v1/review`: the transactions waiting for a category, oldest first, a page at a time. */
export function useReviewInbox() {
  return useInfiniteQuery({
    queryKey: [...REVIEW, 'inbox'],
    queryFn: ({ pageParam }) =>
      call(
        client.GET('/api/v1/review', {
          params: { query: pageParam === null ? {} : { after: pageParam } },
        }),
      ),
    initialPageParam: null as string | null,
    getNextPageParam: (page) => page.next_cursor,
  })
}

/**
 * `POST /api/v1/review/{id}/undo`: takes back the category, split or transfer just given to a
 * transaction, which waits in Review again as before. The lists and undecided groups reload afterwards, whether
 * it worked or not; a refusal throws an ApiError.
 */
export function useUndoReview() {
  const queryClient = useQueryClient()
  return useMutation({
    mutationFn: (id: number) =>
      call(
        client.POST('/api/v1/review/{id}/undo', {
          params: { path: { id } },
          headers: { 'Content-Type': 'application/json' },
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
