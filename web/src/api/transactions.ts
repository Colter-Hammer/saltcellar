import { useInfiniteQuery, useMutation, useQuery, useQueryClient } from '@tanstack/vue-query'
import { computed, type MaybeRefOrGetter, toValue } from 'vue'
import { call, client } from './client'
import type { TransactionFilter } from '@/lib/transactions'
import type { components, operations } from './generated/schema'

export type TransactionRow = components['schemas']['TransactionRow']
export type Transaction = components['schemas']['Transaction']
type Tag = components['schemas']['Tag']
type ListQuery = NonNullable<operations['getTransactions']['parameters']['query']>

/**
 * The search and filters as the API's query takes them. `likely_slips` isn't one, since it only marks
 * rows, nor is `dropped`: it shows Recently dropped by bank instead of the list.
 */
function listQuery(filter: TransactionFilter): ListQuery {
  const { account, payee, tag, undecided, needs_a_look, group, except, counted } = filter
  const { auto_categorized, imported_uncategorized } = filter
  const text = (['q', 'category', 'from', 'to'] as const).flatMap((key) => {
    const value = filter[key]
    return value === undefined ? [] : [[key, value]]
  })
  return {
    ...(Object.fromEntries(text) as Pick<ListQuery, 'q' | 'category' | 'from' | 'to'>),
    ...(account !== undefined && { account: Number(account) }),
    ...(group !== undefined && { group: Number(group) }),
    ...(except !== undefined && { except }),
    ...(counted !== undefined && { counted: counted === 'true' }),
    ...(payee !== undefined && { payee: Number(payee) }),
    ...(tag !== undefined && { tag: Number(tag) }),
    ...(undecided !== undefined && { undecided: undecided === 'true' }),
    ...(needs_a_look !== undefined && { needs_a_look: needs_a_look === 'true' }),
    ...(auto_categorized !== undefined && { auto_categorized: auto_categorized === 'true' }),
    ...(imported_uncategorized !== undefined && {
      imported_uncategorized: imported_uncategorized === 'true',
    }),
  }
}

/**
 * `GET /api/v1/transactions`, a page at a time: the ones `filter` picks, newest first by date then
 * id, each page starting after the last one's cursor. Not while it shows Recently dropped by bank.
 */
export function useTransactions(filter: MaybeRefOrGetter<TransactionFilter> = {}) {
  return useInfiniteQuery({
    queryKey: computed(() => ['transactions', 'list', toValue(filter)]),
    enabled: computed(() => toValue(filter).dropped === undefined),
    queryFn: ({ pageParam }) =>
      call(
        client.GET('/api/v1/transactions', {
          params: {
            query: {
              ...listQuery(toValue(filter)),
              ...(pageParam !== null && { after: pageParam }),
            },
          },
        }),
      ),
    initialPageParam: null as string | null,
    getNextPageParam: (page) => page.next_cursor,
  })
}

/** `GET /api/v1/transactions/{id}`: one transaction in full; a `not_found` ApiError if none. */
export function useTransaction(id: MaybeRefOrGetter<number>) {
  return useQuery({
    queryKey: computed(() => ['transactions', toValue(id)]),
    queryFn: () =>
      call(client.GET('/api/v1/transactions/{id}', { params: { path: { id: toValue(id) } } })),
    retry: false,
  })
}

/**
 * `PUT /api/v1/transactions/{id}/category`: sets or changes its category. The lists, details and
 * undecided groups reload afterwards, whether it worked or not; a refusal throws an ApiError.
 */
export function useSetCategory() {
  const queryClient = useQueryClient()
  return useMutation({
    mutationFn: ({ id, categoryId }: { id: number; categoryId: number }) =>
      call(
        client.PUT('/api/v1/transactions/{id}/category', {
          params: { path: { id } },
          body: { category_id: categoryId },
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

export type SplitLineEntry = components['schemas']['SplitLineEntry']

/**
 * `PUT /api/v1/transactions/{id}/splits`: splits it into lines adding up to its amount, in place of
 * any it had. The lists, details and undecided groups reload afterwards, whether it worked or not;
 * a refusal throws an ApiError.
 */
export function useSetSplits() {
  const queryClient = useQueryClient()
  return useMutation({
    mutationFn: ({ id, lines }: { id: number; lines: SplitLineEntry[] }) =>
      call(
        client.PUT('/api/v1/transactions/{id}/splits', {
          params: { path: { id } },
          body: { lines },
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

export type TransactionChange = components['schemas']['TransactionChange']

/**
 * `PATCH /api/v1/transactions/{id}`: changes its payee, memo, tags or exclusion from budgets. The
 * lists, details, payees and tags reload afterwards, whether it worked or not; a refusal throws an
 * ApiError.
 */
export function useEditTransaction() {
  const queryClient = useQueryClient()
  return useMutation({
    mutationFn: ({ id, change }: { id: number; change: TransactionChange }) =>
      call(client.PATCH('/api/v1/transactions/{id}', { params: { path: { id } }, body: change })),
    onSettled: () =>
      Promise.all(
        ['transactions', 'payees', 'tags', 'undecided'].map((key) =>
          queryClient.invalidateQueries({ queryKey: [key] }),
        ),
      ),
  })
}

/** `GET /api/v1/tags`: every tag, by name, for the tag filter. */
export function useTags() {
  return useQuery({
    queryKey: ['tags'],
    queryFn: async (): Promise<Tag[]> => (await call(client.GET('/api/v1/tags'))).tags,
  })
}

export type ManualEntry = components['schemas']['ManualEntry']
type Payee = components['schemas']['Payee']

/** `GET /api/v1/payees`: every payee, by name, for the entry form and Rules & payees. */
export function usePayees() {
  return useQuery({
    queryKey: ['payees'],
    queryFn: async (): Promise<Payee[]> => (await call(client.GET('/api/v1/payees'))).payees,
  })
}

/**
 * Entering, editing and deleting manual transactions, deleting rows from the bank and excluding
 * any row from budgets. Each reloads the transactions, payees, tags
 * and accounts afterwards, whether it worked or not, and throws an ApiError when it didn't: a
 * `validation_failed` names the fields.
 */
export function useManualEdits() {
  const queryClient = useQueryClient()
  async function edit<T>(request: Promise<T>): Promise<T> {
    try {
      return await request
    } finally {
      await Promise.all(
        ['transactions', 'payees', 'tags', 'accounts'].map((key) =>
          queryClient.invalidateQueries({ queryKey: [key] }),
        ),
      )
    }
  }
  return {
    /** `POST /api/v1/transactions`: enters one; resolves to it. */
    create: (entry: ManualEntry) =>
      edit(call(client.POST('/api/v1/transactions', { body: entry }))),
    /** `PUT /api/v1/transactions/{id}`: replaces every field; resolves to it. */
    change: (id: number, entry: ManualEntry) =>
      edit(
        call(client.PUT('/api/v1/transactions/{id}', { params: { path: { id } }, body: entry })),
      ),
    /**
     * `DELETE /api/v1/transactions/{id}`, marked JSON as every changing request must be. A row from
     * the bank is gone for good: the next sync skips its id.
     */
    remove: (id: number) =>
      edit(
        call(
          client.DELETE('/api/v1/transactions/{id}', {
            params: { path: { id } },
            headers: { 'Content-Type': 'application/json' },
          }),
        ),
      ),
    /** `PUT /api/v1/transactions/{id}/excluded`: leaves it out of budgets, or counts it again. */
    exclude: (id: number, excluded: boolean) =>
      edit(
        call(
          client.PUT('/api/v1/transactions/{id}/excluded', {
            params: { path: { id } },
            body: { excluded },
          }),
        ),
      ),
  }
}
