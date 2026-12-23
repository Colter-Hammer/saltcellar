import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { flushPromises, mount } from '@vue/test-utils'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { defineComponent } from 'vue'
import { useSetReviewMode } from './payees'
import { usePayees } from './transactions'

afterEach(() => {
  vi.unstubAllGlobals()
})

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
  let used:
    { payees: ReturnType<typeof usePayees>; set: ReturnType<typeof useSetReviewMode> } | undefined
  const Host = defineComponent({
    setup() {
      used = { payees: usePayees(), set: useSetReviewMode() }
      return () => null
    },
  })
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  mount(Host, { global: { plugins: [[VueQueryPlugin, { queryClient }]] } })
  await flushPromises()
  if (used === undefined) throw new Error('the host never ran its setup')
  return { ...used, sent }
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
