import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { flushPromises, mount } from '@vue/test-utils'
import { afterEach, expect, it, vi } from 'vitest'
import { defineComponent } from 'vue'
import { useDecideTransfer, useTransfers } from './transfers'

afterEach(() => {
  vi.unstubAllGlobals()
})

/** What `use` returns inside a mounted component. */
function mounted<T>(use: () => T): T {
  const used: T[] = []
  const Host = defineComponent({
    setup() {
      used.push(use())
      return () => null
    },
  })
  mount(Host, { global: { plugins: [[VueQueryPlugin, { queryClient: new QueryClient() }]] } })
  const [first] = used
  if (first === undefined) throw new Error('not mounted')
  return first
}

it.each(['confirm', 'reject', 'unmatch'] as const)(
  'sends %s to its own address and reloads the transfers',
  async (decision) => {
    const sent: string[] = []
    vi.stubGlobal(
      'fetch',
      vi.fn((request: Request) => {
        sent.push(`${request.method} ${new URL(request.url).pathname}`)
        return Promise.resolve(
          request.method === 'POST'
            ? new Response(null, { status: 204 })
            : Response.json({ candidates: [], matched: [] }),
        )
      }),
    )
    const used = mounted(() => ({ list: useTransfers(), decide: useDecideTransfer() }))
    await flushPromises()
    expect(used.list.data.value).toEqual({ candidates: [], matched: [] })
    await used.decide.mutateAsync({ id: 4, decision })
    expect(sent).toEqual([
      'GET /api/v1/transfers',
      `POST /api/v1/transfers/4/${decision}`,
      'GET /api/v1/transfers',
    ])
  },
)
