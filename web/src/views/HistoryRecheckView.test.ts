import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'
import { afterEach, expect, it, vi } from 'vitest'
import type { RecheckPayee } from '@/api/historyRecheck'
import type { RuleSuggestion } from '@/api/ruleSuggestions'
import HistoryRecheckView from './HistoryRecheckView.vue'

enableAutoUnmount(afterEach)
afterEach(() => {
  vi.unstubAllGlobals()
  document.body.innerHTML = ''
})

const GAS = 11
const FOOD = 12

/** Payee `id`, usually Gas, with these rows in Food. */
const slips = (id: number, rows: number[]): RecheckPayee => ({
  payee_id: id,
  payee: `Demo ${String(id)}`,
  usual_category_id: GAS,
  usual_rows: 8,
  categorized_rows: 8 + rows.length,
  flagged: rows.map((row) => ({
    id: row,
    date: `2026-01-0${String(row % 10)}`,
    amount_minor: -500,
    category_id: FOOD,
  })),
})

const groups = [
  {
    id: 1,
    name: 'Daily',
    hidden: false,
    icon: null,
    categories: [
      { id: GAS, name: 'Gas', hidden: false },
      { id: FOOD, name: 'Food', hidden: false },
    ],
  },
]

const suggestion: RuleSuggestion = {
  id: 5,
  payee_id: 1,
  conditions: [{ type: 'payee_is', payee_id: 1 }],
  actions: [{ type: 'set_category', category_id: GAS }],
  drops_always_review: false,
}

/** The screen over two payees' slips. The fake server drops the rows it's sent, unless refusing. */
async function open() {
  const server = {
    payees: [slips(1, [11, 12]), slips(2, [21, 22, 23])],
    suggestions: [] as RuleSuggestion[],
    brings: [] as RuleSuggestion[],
    refuses: false,
    sent: [] as unknown[],
  }
  async function answer(request: Request): Promise<Response> {
    const { pathname } = new URL(request.url)
    const at = pathname.replace('/api/v1/', '')
    if (request.method === 'POST') {
      if (!at.startsWith('history-recheck/')) {
        server.suggestions = []
        return new Response(null, { status: 204 })
      }
      const body = (await request.json()) as { rows: { id: number }[] }
      server.sent.push([at, body])
      if (server.refuses) {
        const error = { code: 'recheck_changed', message: 'The history changed.' }
        return Response.json({ error }, { status: 409 })
      }
      const gone = new Set(body.rows.map(({ id }) => id))
      server.payees = server.payees
        .map((payee) => ({ ...payee, flagged: payee.flagged.filter(({ id }) => !gone.has(id)) }))
        .filter(({ flagged }) => flagged.length > 0)
      server.suggestions = server.brings
      return new Response(null, { status: 204 })
    }
    if (at === 'history-recheck') return Response.json({ payees: server.payees })
    if (at === 'categories') return Response.json({ groups })
    if (at === 'rule-suggestions') return Response.json({ suggestions: server.suggestions })
    if (at === 'payees') return Response.json({ payees: [{ id: 1, name: 'Demo 1' }] })
    if (at === 'accounts') return Response.json({ accounts: [] })
    if (at === 'tags') return Response.json({ tags: [] })
    return Response.json({ currency: 'USD', timezone: 'UTC' })
  }
  vi.stubGlobal('fetch', vi.fn(answer))
  const wrapper = mount(HistoryRecheckView, {
    attachTo: document.body,
    global: {
      plugins: [[VueQueryPlugin, { queryClient: new QueryClient() }]],
      stubs: { RouterLink: { template: '<a><slot /></a>' } },
    },
  })
  await vi.waitFor(() => {
    expect(wrapper.findAll('[data-payee]')).toHaveLength(2)
  })
  const card = (id: number) => wrapper.find(`[data-payee="${String(id)}"]`)
  /** Presses card `id`'s button `name`, the `nth` of them. */
  const press = async (id: number, name: string, nth = 0) => {
    const named = card(id)
      .findAll('button')
      .filter((button) => button.text() === name)
    await named[nth]?.trigger('click')
    await flushPromises()
  }
  const said = () => wrapper.get('[role="status"]').text()
  /** Past the moment presses are ignored for. */
  const settled = () => new Promise((resolve) => globalThis.setTimeout(resolve, 450))
  return { server, wrapper, card, press, said, settled }
}

it('says what is usual, fixes all of one payee and keeps all of another', async () => {
  const { server, wrapper, card, press, said, settled } = await open()
  expect(card(1).text()).toContain('Usually Gas (8 of 10). 2 are labelled otherwise.')
  // Twice at once: only the first counts.
  await Promise.all([press(1, 'Fix all → Gas'), press(1, 'Fix all → Gas')])
  await vi.waitFor(() => {
    expect(card(1).exists()).toBe(false)
  })
  expect(server.sent).toHaveLength(1)
  expect(said()).toBe('Demo 1: 2 transactions fixed to Gas.')
  await vi.waitFor(() => {
    expect(document.activeElement).toBe(card(2).get('h2').element)
  })
  // The second half of a double press lands on the card that moved up.
  await press(2, 'Fix all → Gas')
  expect(server.sent).toHaveLength(1)
  await settled()
  await press(2, 'Keep all')
  await vi.waitFor(() => {
    expect(wrapper.text()).toContain('No likely slips in your history.')
  })
  expect(said()).toBe('Demo 2: 3 transactions kept as they are.')
  const seen = (ids: number[]) => ids.map((id) => ({ id, category_id: FOOD }))
  expect(server.sent).toEqual([
    ['history-recheck/fix', { category_id: GAS, rows: seen([11, 12]) }],
    ['history-recheck/keep', { rows: seen([21, 22, 23]) }],
  ])
})

it('fixes and keeps one by one, moving on to the row that took its place', async () => {
  const { server, card, press, said, settled } = await open()
  await press(2, 'One by one')
  const rows = () => card(2).findAll('[data-slip]')
  expect(rows()[0]?.text().replace(/\s+/g, ' ')).toBe('Jan 1, 2026−$5.00 Food → Gas')
  await press(2, 'Keep', 1)
  await vi.waitFor(() => {
    expect(rows()).toHaveLength(2)
    expect(document.activeElement).toBe(rows()[1]?.element)
  })
  expect(said()).toBe('Demo 2: 1 transaction kept as it is.')
  await settled()
  await press(2, 'Fix')
  await vi.waitFor(() => {
    expect(rows()).toHaveLength(1)
  })
  expect(server.sent).toEqual([
    ['history-recheck/keep', { rows: [{ id: 22, category_id: FOOD }] }],
    ['history-recheck/fix', { category_id: GAS, rows: [{ id: 21, category_id: FOOD }] }],
  ])
})

it('says why a decision was refused, and lists what is there now', async () => {
  const { server, wrapper, card, press } = await open()
  server.refuses = true
  server.payees = [slips(2, [21])]
  await press(1, 'Fix all → Gas')
  await vi.waitFor(() => {
    expect(wrapper.get('[role="alert"]').text()).toBe('The history changed.')
    expect(document.activeElement).toBe(wrapper.get('[role="alert"]').element)
    expect(card(1).exists()).toBe(false)
  })
})

it('offers the rule the fixes suggest before the other cards', async () => {
  const { server, wrapper, card, press, said, settled } = await open()
  server.brings = [suggestion]
  await press(1, 'Fix all → Gas')
  const rule = '[aria-label="Make a rule"]'
  await vi.waitFor(() => {
    expect(document.activeElement).toBe(wrapper.get(`${rule} h2`).element)
  })
  expect(card(2).attributes('style')).toContain('display: none')
  await settled()
  await wrapper.findAll(`${rule} button`)[1]?.trigger('click')
  await vi.waitFor(() => {
    expect(wrapper.find(rule).exists()).toBe(false)
  })
  expect(said()).toBe('Suggestion dismissed.')
  expect(card(2).attributes('style') ?? '').not.toContain('none')
})
