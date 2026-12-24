import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { flushPromises, mount } from '@vue/test-utils'
import { afterEach, expect, it, vi } from 'vitest'
import { defineComponent } from 'vue'
import { useDecideTransfer, useMakeTransfer, useTransfers } from './transfers'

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
            : Response.json({ candidates: [], lone: [], matched: [] }),
        )
      }),
    )
    const used = mounted(() => ({ list: useTransfers(), decide: useDecideTransfer() }))
    await flushPromises()
    expect(used.list.data.value).toEqual({ candidates: [], lone: [], matched: [] })
    await used.decide.mutateAsync({ id: 4, decision })
    expect(sent).toEqual([
      'GET /api/v1/transfers',
      `POST /api/v1/transfers/4/${decision}`,
      'GET /api/v1/transfers',
    ])
  },
)

it('makes a transaction a transfer with an account', async () => {
  const sent: unknown[] = []
  vi.stubGlobal(
    'fetch',
    vi.fn(async (request: Request) => {
      sent.push(request.method, new URL(request.url).pathname, await request.json())
      return Response.json({ id: 7 })
    }),
  )
  const make = mounted(() => useMakeTransfer())
  expect(await make.mutateAsync({ id: 7, accountId: 3 })).toEqual({ id: 7 })
  expect(sent).toEqual(['PUT', '/api/v1/transactions/7/transfer', { account_id: 3 }])
})
