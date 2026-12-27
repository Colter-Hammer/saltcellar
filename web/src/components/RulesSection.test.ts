import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { flushPromises, mount } from '@vue/test-utils'
import { afterEach, expect, it, vi } from 'vitest'
import RulesSection from './RulesSection.vue'

afterEach(() => {
  vi.unstubAllGlobals()
  document.body.innerHTML = ''
})

const refusal = (status: number, message: string) =>
  Response.json({ error: { code: 'refused', message } }, { status })

/** The section with two fake rules; `change` answers a change, and may take rules away. */
async function show(change: (request: Request, rules: { id: number }[]) => Response) {
  const rules = ['Rule A', 'Rule B'].map((name, index) => ({
    id: index + 1,
    name,
    enabled: true,
    conditions: [{ type: 'money_out' }],
    actions: [{ type: 'send_to_review' }],
  }))
  const lists: Record<string, unknown> = {
    '/api/v1/rules': { rules },
    '/api/v1/payees': { payees: [] },
    '/api/v1/accounts': { accounts: [] },
    '/api/v1/categories': { groups: [] },
    '/api/v1/tags': { tags: [] },
    '/api/v1/household': { currency: 'USD', timezone: 'America/Chicago' },
    '/api/v1/profile': { display_locale: 'en-US', week_start: 0 },
  }
  vi.stubGlobal(
    'fetch',
    vi.fn((request: Request) =>
      Promise.resolve(
        request.method === 'GET'
          ? Response.json(lists[new URL(request.url).pathname])
          : change(request, rules),
      ),
    ),
  )
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const section = mount(RulesSection, {
    attachTo: document.body,
    global: { plugins: [[VueQueryPlugin, { queryClient }]] },
  })
  await flushPromises()
  return section
}

it('says which rule couldn’t be changed, though a later one could', async () => {
  const section = await show((request) =>
    request.url.includes('/rules/1/')
      ? refusal(500, 'Something broke.')
      : new Response(null, { status: 204 }),
  )
  const [a, b] = section.findAll('input')
  await Promise.all([a?.setValue(false), b?.setValue(false)])
  await vi.waitFor(() => {
    expect(section.get('[role="alert"]').text()).toBe("Rule A wasn't changed. Something broke.")
  })
})

it('says so when the rule was deleted already', async () => {
  const section = await show((_request, rules) => {
    rules.shift()
    return refusal(404, "There's no such rule.")
  })
  await section.get('[aria-label="Delete Rule A"]').trigger('click')
  await section.get('[role="alertdialog"] button').trigger('click')
  await vi.waitFor(() => {
    expect(section.get('[role="status"]').text()).toBe('Rule A was already deleted.')
  })
  await flushPromises()
  expect(document.activeElement).toBe(section.get('[role="status"]').element)
  expect(section.findAll('li')).toHaveLength(1)
})

it('keeps the question, with why, when a delete fails', async () => {
  const section = await show(() => refusal(500, 'Something broke.'))
  await section.get('[aria-label="Delete Rule A"]').trigger('click')
  await section.get('[role="alertdialog"] button').trigger('click')
  await vi.waitFor(() => {
    expect(section.get('[role="alertdialog"] [role="alert"]').text()).toBe('Something broke.')
  })
})
