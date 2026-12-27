import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { flushPromises, mount } from '@vue/test-utils'
import { afterEach, expect, it, vi } from 'vitest'
import { defineComponent } from 'vue'
import { useDismissSuggestion } from './ruleSuggestions'
import {
  countPastTransactions,
  useApplyToPast,
  useDeleteRule,
  useRules,
  useSaveRule,
  useSetRuleEnabled,
} from './rules'

afterEach(() => {
  vi.unstubAllGlobals()
})

const Host = defineComponent({
  setup: () => ({
    rules: useRules(),
    set: useSetRuleEnabled(),
    remove: useDeleteRule(),
    save: useSaveRule(),
    apply: useApplyToPast(),
    dismiss: useDismissSuggestion(),
  }),
  render: () => null,
})

/** The rules hooks on a fake server with rule 1, enabled; `answer` answers each change. */
async function setUp(answer: () => Response | Promise<Response>) {
  const sent: string[] = []
  let rules = [{ id: 1, name: 'Fake rule', enabled: true, conditions: [], actions: [] }]
  vi.stubGlobal(
    'fetch',
    vi.fn(async (request: Request) => {
      const { pathname } = new URL(request.url)
      const body = await request.text()
      sent.push(`${request.method} ${pathname} ${body}`)
      if (request.method === 'GET') return Response.json({ rules })
      const response = await answer()
      if (response.ok) {
        rules =
          request.method === 'DELETE'
            ? []
            : rules.map((rule) => ({ ...rule, ...(JSON.parse(body) as { enabled: boolean }) }))
      }
      return response
    }),
  )
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const { vm } = mount(Host, { global: { plugins: [[VueQueryPlugin, { queryClient }]] } })
  await flushPromises()
  sent.length = 0
  const enabled = () => queryClient.getQueryData<{ enabled: boolean }[]>(['rules'])?.[0]?.enabled
  return { set: vm.set, remove: vm.remove, sent, enabled }
}

const done = () => new Response(null, { status: 204 })
const gone = () =>
  Response.json({ error: { code: 'not_found', message: 'Gone.' } }, { status: 404 })

it('turns a rule off and reloads the rules', async () => {
  const { set, sent, enabled } = await setUp(done)
  await set.mutateAsync({ id: 1, enabled: false })
  expect(sent).toEqual(['PUT /api/v1/rules/1/enabled {"enabled":false}', 'GET /api/v1/rules '])
  expect(enabled()).toBe(false)
})

it('shows quick changes at once, sends them in order and reloads once', async () => {
  const answers: ((response: Response) => void)[] = []
  const { set, sent, enabled } = await setUp(
    () => new Promise<Response>((resolve) => answers.push(resolve)),
  )
  const both = [
    set.mutateAsync({ id: 1, enabled: false }),
    set.mutateAsync({ id: 1, enabled: true }),
  ]
  await flushPromises()
  expect(enabled()).toBe(true)
  expect(sent).toEqual(['PUT /api/v1/rules/1/enabled {"enabled":false}'])
  answers[0]?.(done())
  await flushPromises()
  expect(enabled()).toBe(true)
  answers[1]?.(done())
  await Promise.all(both)
  expect(sent).toEqual([
    'PUT /api/v1/rules/1/enabled {"enabled":false}',
    'PUT /api/v1/rules/1/enabled {"enabled":true}',
    'GET /api/v1/rules ',
  ])
  expect(enabled()).toBe(true)
})

it('puts the rule back when the server is out of reach', async () => {
  const { set, enabled } = await setUp(done)
  vi.stubGlobal('fetch', vi.fn().mockRejectedValue(new TypeError('Failed to fetch')))
  await expect(set.mutateAsync({ id: 1, enabled: false })).rejects.toThrow()
  expect(enabled()).toBe(true)
})

it('goes back to what was saved when quick changes all fail', async () => {
  const { set, enabled } = await setUp(done)
  vi.stubGlobal('fetch', vi.fn().mockRejectedValue(new TypeError('Failed to fetch')))
  const both = [
    set.mutateAsync({ id: 1, enabled: false }),
    set.mutateAsync({ id: 1, enabled: true }),
  ]
  expect((await Promise.allSettled(both)).map(({ status }) => status)).toEqual([
    'rejected',
    'rejected',
  ])
  expect(enabled()).toBe(true)
})

it('keeps the first of two changes when only the second fails', async () => {
  let calls = 0
  const { set, enabled } = await setUp(() => (++calls === 1 ? done() : gone()))
  const both = [
    set.mutateAsync({ id: 1, enabled: false }),
    set.mutateAsync({ id: 1, enabled: true }),
  ]
  await Promise.allSettled(both)
  expect(enabled()).toBe(false)
})

it('deletes a rule and reloads the rules, refused or not', async () => {
  const ok = await setUp(done)
  await ok.remove.mutateAsync(1)
  expect(ok.sent).toEqual(['DELETE /api/v1/rules/1 ', 'GET /api/v1/rules '])
  expect(ok.enabled()).toBeUndefined()

  const refused = await setUp(gone)
  await expect(refused.remove.mutateAsync(1)).rejects.toThrow('Gone.')
  expect(refused.sent).toEqual(['DELETE /api/v1/rules/1 ', 'GET /api/v1/rules '])
})

it('adds, changes and applies a rule', async () => {
  const sent: string[] = []
  vi.stubGlobal(
    'fetch',
    vi.fn(async (request: Request) => {
      sent.push(`${request.method} ${new URL(request.url).pathname} ${await request.text()}`)
      if (request.method === 'PUT') return done()
      return Response.json(request.url.endsWith('/past') ? { transactions: 3 } : { id: 7 })
    }),
  )
  const queryClient = new QueryClient()
  const { vm } = mount(Host, { global: { plugins: [[VueQueryPlugin, { queryClient }]] } })
  const reloaded = vi.spyOn(queryClient, 'invalidateQueries')
  const rule = { name: 'Fake', conditions: [], actions: [] }
  expect(await vm.save.mutateAsync({ rule })).toBe(7)
  expect(await vm.save.mutateAsync({ id: 4, rule })).toBe(4)
  expect(reloaded.mock.calls).toEqual([[{ queryKey: ['rules'] }], [{ queryKey: ['rules'] }]])
  sent.splice(0, sent.length, ...sent.filter((call) => !call.startsWith('GET')))
  reloaded.mockClear()
  expect(await countPastTransactions(4)).toBe(3)
  expect(await vm.apply.mutateAsync(4)).toBe(3)
  expect(reloaded).toHaveBeenCalledWith({ queryKey: ['transactions'] })
  const body = JSON.stringify(rule)
  expect(sent).toEqual([
    `POST /api/v1/rules ${body}`,
    `PUT /api/v1/rules/4 ${body}`,
    'GET /api/v1/rules/4/past ',
    'POST /api/v1/rules/4/past ',
  ])
})

it('makes a rule of a suggestion, or dismisses it, and reloads what that changes', async () => {
  const sent: string[] = []
  vi.stubGlobal(
    'fetch',
    vi.fn(async (request: Request) => {
      if (request.method === 'GET') return Response.json({ rules: [] })
      sent.push(`${request.method} ${new URL(request.url).pathname} ${await request.text()}`)
      return request.url.endsWith('/accept') ? Response.json({ id: 7 }, { status: 201 }) : done()
    }),
  )
  const queryClient = new QueryClient()
  const { vm } = mount(Host, { global: { plugins: [[VueQueryPlugin, { queryClient }]] } })
  const reloaded = vi.spyOn(queryClient, 'invalidateQueries')
  const rule = { name: 'Fake', conditions: [], actions: [] }
  const suggestions = [{ queryKey: ['transactions', 'rule-suggestions'] }]
  expect(await vm.save.mutateAsync({ suggestion: 3, rule })).toBe(7)
  expect(reloaded.mock.calls).toEqual([
    [{ queryKey: ['rules'] }],
    suggestions,
    [{ queryKey: ['payees'] }],
  ])
  reloaded.mockClear()
  await vm.dismiss.mutateAsync(4)
  expect(reloaded.mock.calls).toEqual([suggestions])
  expect(sent).toEqual([
    `POST /api/v1/rule-suggestions/3/accept ${JSON.stringify(rule)}`,
    'POST /api/v1/rule-suggestions/4/dismiss ',
  ])
})
