import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, ref } from 'vue'
import { RULE_SUGGESTIONS, type RuleSuggestion } from '@/api/ruleSuggestions'
import { namesById } from './rules'
import { suggestedRule, useOffered, useRuleNames } from './ruleSuggestions'

enableAutoUnmount(afterEach)
afterEach(() => {
  vi.unstubAllGlobals()
})

const suggestion = (id: number, payee_id: number | null = 1): RuleSuggestion => ({
  id,
  payee_id,
  conditions: [{ type: 'payee_is', payee_id: 1 }],
  actions: [{ type: 'set_category', category_id: 3 }],
  drops_always_review: false,
})

/** What `use` returns in a component, on a fake server answering `get`. */
async function inSetup<T extends object>(use: () => T, get: (path: string) => Response) {
  vi.stubGlobal(
    'fetch',
    vi.fn((request: Request) => Promise.resolve(get(new URL(request.url).pathname))),
  )
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  let used: T | undefined
  const Host = defineComponent({
    setup() {
      used = use()
      return () => null
    },
  })
  mount(Host, { global: { plugins: [[VueQueryPlugin, { queryClient }]] } })
  await flushPromises()
  if (used === undefined) throw new Error('the host never ran its setup')
  return { used, queryClient }
}

describe('suggestedRule', () => {
  const names = (payee: string) => ({
    payees: namesById([{ id: 1, name: payee }]),
    accounts: namesById(),
    categories: namesById([{ id: 3, name: 'Groceries' }]),
    tags: namesById(),
  })

  it('names the rule after its payee and category', () => {
    const { conditions, actions } = suggestion(7)
    expect(suggestedRule(suggestion(7), names('Corner Market'))).toEqual({
      name: 'Corner Market: Groceries',
      conditions,
      actions,
    })
    expect(suggestedRule(suggestion(7, null), names('Corner Market')).name).toBe('Groceries')
    const other: RuleSuggestion = {
      ...suggestion(7),
      actions: [{ type: 'mark_transfer_to', account_id: 2 }],
    }
    expect(suggestedRule(other, names('Corner Market')).name).toBe('Corner Market')
  })

  it('cuts a name that would be refused as too long', () => {
    const { name } = suggestedRule(suggestion(7), names('é'.repeat(64)))
    expect(name).toBe(`${'é'.repeat(63)}…`)
  })
})

describe('useRuleNames', () => {
  const lists: Record<string, unknown> = {
    '/api/v1/payees': { payees: [{ id: 1, name: 'Corner Market' }] },
    '/api/v1/accounts': { accounts: [] },
    '/api/v1/categories': { groups: [] },
    '/api/v1/tags': { tags: [] },
  }

  it('waits for every list, and says why one won’t come', async () => {
    const { used } = await inSetup(useRuleNames, (path) => Response.json(lists[path]))
    expect(used.names.value?.payees.get(1)).toBe('Corner Market')
    expect(used.failure.value).toBe('')

    const broken = await inSetup(useRuleNames, (path) =>
      path === '/api/v1/tags'
        ? Response.json({ error: { code: 'internal', message: 'Broken.' } }, { status: 500 })
        : Response.json(lists[path]),
    )
    expect(broken.used.names.value).toBeUndefined()
    expect(broken.used.failure.value).toBe('Broken.')
  })
})

describe('useOffered', () => {
  /** On a server with `waiting`; `change` makes it `next`, as an action would. */
  async function setUp(waiting: RuleSuggestion[]) {
    const payee = ref<number | null>(1)
    const { used, queryClient } = await inSetup(
      () => useOffered(() => payee.value),
      () => Response.json({ suggestions: waiting }),
    )
    async function change(next: RuleSuggestion[]) {
      waiting = next
      await queryClient.invalidateQueries({ queryKey: RULE_SUGGESTIONS })
      await flushPromises()
    }
    return { offer: used, queryClient, payee, change, shown: () => used.current.value?.id }
  }

  it('offers only what the action brought for its payee, one at a time', async () => {
    const { offer, payee, change, shown } = await setUp([suggestion(1)])
    offer.catchUp()
    await change([suggestion(1), suggestion(2, 5), suggestion(3), suggestion(4)])
    expect(shown()).toBeUndefined()
    offer.offerNew()
    expect(shown()).toBe(3)
    offer.next()
    expect(shown()).toBe(4)
    offer.next()
    expect(shown()).toBeUndefined()
    offer.next()
    payee.value = 5
    expect(shown()).toBe(2)
    offer.clear()
    expect(shown()).toBeUndefined()
  })

  it('offers what has loaded, before the query has told the components', async () => {
    const { offer, queryClient, shown } = await setUp([])
    offer.catchUp()
    queryClient.setQueryData(RULE_SUGGESTIONS, [suggestion(1)])
    offer.offerNew()
    expect(shown()).toBe(1)
    queryClient.setQueryData(RULE_SUGGESTIONS, [])
    offer.offerNew()
    expect(shown()).toBeUndefined()
  })

  it('doesn’t offer what settling one brought', async () => {
    const { offer, change, shown } = await setUp([])
    offer.catchUp()
    await change([suggestion(1)])
    offer.offerNew()
    offer.hold(true)
    await change([suggestion(2)])
    offer.next()
    offer.offerNew()
    expect(shown()).toBeUndefined()
  })

  it('goes with its suggestion, unless it’s held', async () => {
    const { offer, change, shown } = await setUp([])
    offer.catchUp()
    await change([suggestion(1)])
    offer.offerNew()
    offer.hold(true)
    await change([])
    expect([shown(), offer.held.value]).toEqual([1, true])
    offer.hold(false)
    expect([shown(), offer.held.value]).toEqual([undefined, false])
  })

  it('offers nothing when the suggestions never loaded', async () => {
    const { used } = await inSetup(
      () => useOffered(() => 1),
      () => Response.json({ error: { code: 'internal', message: 'Broken.' } }, { status: 500 }),
    )
    used.offerNew()
    expect(used.current.value).toBeUndefined()
  })
})
