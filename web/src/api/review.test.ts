import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { flushPromises, mount } from '@vue/test-utils'
import { afterEach, expect, it, vi } from 'vitest'
import { defineComponent } from 'vue'
import { useReviewCount, useReviewInbox } from './review'

afterEach(() => {
  vi.unstubAllGlobals()
})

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
  let used: ReturnType<typeof use> | undefined
  const Host = defineComponent({
    setup() {
      used = use()
      return () => null
    },
  })
  mount(Host, { global: { plugins: [[VueQueryPlugin, { queryClient }]] } })
  await flushPromises()
  expect(used?.count.data.value).toBe(2)
  expect(used?.inbox.hasNextPage.value).toBe(true)
  await used?.inbox.fetchNextPage()
  expect(used?.inbox.hasNextPage.value).toBe(false)
  expect(sent).toEqual(['/api/v1/review/count', '/api/v1/review', '/api/v1/review?after=x'])

  sent.length = 0
  await queryClient.invalidateQueries({ queryKey: ['transactions'] })
  expect(sent).toContain('/api/v1/review/count')
  expect(sent).toContain('/api/v1/review')
})
