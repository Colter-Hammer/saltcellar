import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { flushPromises, mount } from '@vue/test-utils'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { defineComponent } from 'vue'
import { usePayeeAliases, usePayeeEdits, useSetReviewMode } from './payees'
import { usePayees } from './transactions'

afterEach(() => {
  vi.unstubAllGlobals()
})

/** What `use` returns when a component's setup calls it. */
function inSetup<T>(use: () => T, queryClient: QueryClient): T {
  let used: T | undefined
  const Host = defineComponent({
    setup() {
      used = use()
      return () => null
    },
  })
  mount(Host, { global: { plugins: [[VueQueryPlugin, { queryClient }]] } })
  if (used === undefined) throw new Error('the host never ran its setup')
  return used
}

async function setUp(status: number) {
  const sent: string[] = []
  vi.stubGlobal(
    'fetch',
    vi.fn(async (request: Request) => {
      const { pathname } = new URL(request.url)
      sent.push(`${request.method} ${pathname} ${await request.text()}`)
      if (request.method === 'GET') {
        return Response.json({ payees: [{ id: 1, name: 'Corner Market', review_mode: 'auto' }] })
      }
      if (status === 204) return new Response(null, { status })
      return Response.json({ error: { code: 'not_found', message: 'Gone.' } }, { status })
    }),
  )
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const used = inSetup(() => ({ payees: usePayees(), set: useSetReviewMode() }), queryClient)
  await flushPromises()
  return { ...used, sent, reloaded: vi.spyOn(queryClient, 'invalidateQueries') }
}

describe('useSetReviewMode', () => {
  it('saves the setting and reloads the payees', async () => {
    const { set, sent } = await setUp(204)
    sent.length = 0
    await set.mutateAsync({ id: 1, mode: 'always' })
    expect(sent).toEqual([
      'PUT /api/v1/payees/1/review-mode {"review_mode":"always"}',
      'GET /api/v1/payees ',
    ])
  })

  it('reloads the suggested rules, which a setting may drop', async () => {
    const { set, reloaded } = await setUp(204)
    await set.mutateAsync({ id: 1, mode: 'never' })
    expect(reloaded).toHaveBeenCalledWith({ queryKey: ['transactions', 'rule-suggestions'] })
  })

  it('throws on a refusal and reloads what the server has', async () => {
    const { set, payees } = await setUp(404)
    await expect(set.mutateAsync({ id: 1, mode: 'never' })).rejects.toThrow('Gone.')
    await flushPromises()
    expect(payees.data.value?.[0]?.review_mode).toBe('auto')
  })

  it('puts the old setting back when the server is out of reach', async () => {
    const { set, payees } = await setUp(204)
    vi.stubGlobal('fetch', vi.fn().mockRejectedValue(new TypeError('Failed to fetch')))
    await expect(set.mutateAsync({ id: 1, mode: 'never' })).rejects.toThrow()
    await flushPromises()
    expect(payees.data.value?.[0]?.review_mode).toBe('auto')
  })
})

describe('usePayeeEdits', () => {
  it('merges, adds and removes, reloading the payees each time', async () => {
    const sent: string[] = []
    vi.stubGlobal(
      'fetch',
      vi.fn(async (request: Request) => {
        const { pathname, search } = new URL(request.url)
        sent.push(`${request.method} ${pathname}${search} ${await request.text()}`)
        if (pathname.endsWith('/merge')) return Response.json({ transactions: 2 })
        return new Response(null, { status: 204 })
      }),
    )
    const queryClient = new QueryClient()
    const invalidate = vi.spyOn(queryClient, 'invalidateQueries')
    const edits = inSetup(usePayeeEdits, queryClient)

    expect(await edits.merge(2, 1)).toEqual({ transactions: 2 })
    await edits.addAlias(1, 'demo stall')
    await edits.removeAlias(1, 'demo stall')
    expect(sent).toEqual([
      'POST /api/v1/payees/2/merge {"into":1}',
      'POST /api/v1/payees/1/aliases {"spelling":"demo stall"}',
      'DELETE /api/v1/payees/1/aliases?spelling=demo%20stall ',
    ])
    expect(invalidate).toHaveBeenCalledWith({ queryKey: ['transactions'] })
    // A merge points the rules at the kept payee.
    expect(invalidate).toHaveBeenCalledWith({ queryKey: ['rules'] })
    expect(invalidate).toHaveBeenCalledTimes(12)
  })
})

describe('usePayeeAliases', () => {
  it('reads a payee’s spellings', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn((request: Request) =>
        new URL(request.url).pathname === '/api/v1/payees/7/aliases'
          ? Promise.resolve(Response.json({ aliases: ['demo stall'] }))
          : Promise.resolve(new Response(null, { status: 404 })),
      ),
    )
    const aliases = inSetup(() => usePayeeAliases(7), new QueryClient())
    await flushPromises()
    expect(aliases.data.value).toEqual(['demo stall'])
  })
})
