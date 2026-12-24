import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { flushPromises, mount } from '@vue/test-utils'
import { afterEach, expect, it, vi } from 'vitest'
import { defineComponent } from 'vue'
import { useReviewCount, useReviewInbox, useUndoReview } from './review'

afterEach(() => {
  vi.unstubAllGlobals()
})

/** What `use` returns inside a mounted component. */
function mounted<T>(use: () => T, queryClient = new QueryClient()): T {
  const used: T[] = []
  const Host = defineComponent({
    setup() {
      used.push(use())
      return () => null
    },
  })
  mount(Host, { global: { plugins: [[VueQueryPlugin, { queryClient }]] } })
  const [first] = used
  if (first === undefined) throw new Error('not mounted')
  return first
}

it('reads the count and pages the inbox, and reloads both with the transactions', async () => {
  const sent: string[] = []
  vi.stubGlobal(
    'fetch',
    vi.fn((request: Request) => {
      const { pathname, search } = new URL(request.url)
      sent.push(`${pathname}${search}`)
      if (pathname.endsWith('/count')) return Promise.resolve(Response.json({ count: 2 }))
      const last = search !== ''
      return Promise.resolve(
        Response.json({
          items: [{ transaction: { id: last ? 5 : 4 } }],
          next_cursor: last ? null : 'x',
        }),
      )
    }),
  )
  const queryClient = new QueryClient()
  const use = () => ({ count: useReviewCount(), inbox: useReviewInbox() })
  const used = mounted(use, queryClient)
  await flushPromises()
  expect(used.count.data.value).toBe(2)
  expect(used.inbox.hasNextPage.value).toBe(true)
  await used.inbox.fetchNextPage()
  expect(used.inbox.hasNextPage.value).toBe(false)
  expect(sent).toEqual(['/api/v1/review/count', '/api/v1/review', '/api/v1/review?after=x'])

  sent.length = 0
  await queryClient.invalidateQueries({ queryKey: ['transactions'] })
  expect(sent).toContain('/api/v1/review/count')
  expect(sent).toContain('/api/v1/review')
})

it('undoes a decision and reloads the transactions', async () => {
  const sent: string[] = []
  vi.stubGlobal(
    'fetch',
    vi.fn((request: Request) => {
      sent.push(`${request.method} ${new URL(request.url).pathname}`)
      return Promise.resolve(
        request.method === 'POST'
          ? new Response(null, { status: 204 })
          : Response.json({ count: 1 }),
      )
    }),
  )
  const use = () => ({ count: useReviewCount(), undo: useUndoReview() })
  const used = mounted(use)
  await flushPromises()
  await used.undo.mutateAsync(4)
  expect(sent).toEqual([
    'GET /api/v1/review/count',
    'POST /api/v1/review/4/undo',
    'GET /api/v1/review/count',
  ])
})
