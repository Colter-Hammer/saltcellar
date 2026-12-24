import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { flushPromises, mount } from '@vue/test-utils'
import { afterEach, expect, it, vi } from 'vitest'
import type { LoneLeg, Transfer } from '@/api/transfers'
import TransfersView from './TransfersView.vue'

afterEach(() => {
  vi.unstubAllGlobals()
  document.body.innerHTML = ''
})

function transfer(id: number): Transfer {
  const leg = (amount_minor: number) => ({
    transaction_id: id * 10 + (amount_minor > 0 ? 1 : 0),
    date: '2026-10-20',
    amount_minor,
    payee: null,
    raw_description: 'DEMO',
  })
  return {
    id,
    from_account: `Demo ${String(id)}`,
    to_account: 'Savings',
    from: leg(-500),
    to: leg(500),
    mismatch: false,
  }
}

function loneLeg(id: number): LoneLeg {
  return {
    transaction: {
      transaction_id: id,
      date: '2026-10-20',
      amount_minor: -700,
      payee: `Lone ${String(id)}`,
      raw_description: 'DEMO PMT',
    },
    account_id: 1,
    account: 'Checking',
    reason: 'marked Transfer in Actual, with no other side found',
  }
}

const accounts = [
  { id: 1, name: 'Checking', balances_only: false, closed: false },
  { id: 2, name: 'Savings', balances_only: false, closed: false },
  { id: 3, name: 'Demo fund', balances_only: true, closed: false },
]
const groups = [
  {
    id: 1,
    name: 'Food',
    hidden: false,
    icon: null,
    categories: [{ id: 11, name: 'Groceries', hidden: false }],
  },
]

/** The screen over three candidates and two lone legs; `decide` answers a POST and may change what's listed. */
async function open(
  decide: (list: { candidates: Transfer[]; lone: LoneLeg[] }) => Response | Promise<Response>,
) {
  const list = {
    candidates: [1, 2, 3].map(transfer),
    lone: [loneLeg(71), loneLeg(72)],
    matched: [] as Transfer[],
  }
  const posts: string[] = []
  vi.stubGlobal(
    'fetch',
    vi.fn((request: Request) => {
      const { pathname } = new URL(request.url)
      if (pathname === '/api/v1/accounts') return Promise.resolve(Response.json({ accounts }))
      if (pathname === '/api/v1/categories') return Promise.resolve(Response.json({ groups }))
      if (request.method !== 'GET') {
        posts.push(pathname)
        return Promise.resolve(decide(list))
      }
      return Promise.resolve(
        pathname === '/api/v1/transfers'
          ? Response.json(list)
          : Response.json({ currency: 'USD', timezone: 'UTC' }),
      )
    }),
  )
  const wrapper = mount(TransfersView, {
    attachTo: document.body,
    global: {
      plugins: [[VueQueryPlugin, { queryClient: new QueryClient() }]],
      stubs: { RouterLink: { template: '<a><slot /></a>' } },
    },
  })
  await flushPromises()
  const headings = () =>
    wrapper.findAll('[aria-labelledby="candidates-heading"] h3').map((h) => h.text())
  return { wrapper, posts, headings }
}

it('moves on to the row that took the place of the one decided', async () => {
  const { wrapper, headings } = await open((list) => {
    list.candidates = list.candidates.filter(({ id }) => id !== 2)
    return new Response(null, { status: 204 })
  })
  await wrapper.get('[aria-label="Confirm Demo 2 to Savings"]').trigger('click')
  await vi.waitFor(() => {
    expect(document.activeElement).toBe(wrapper.findAll('h3')[1]?.element)
    expect(headings()).toEqual(['Demo 1 →to Savings', 'Demo 3 →to Savings'])
  })
  expect(wrapper.get('[role="status"]').text()).toBe('Transfer confirmed: Demo 2 to Savings.')
})

it('says why a decision was refused, and lists what is there now', async () => {
  const { wrapper, headings } = await open((list) => {
    list.candidates = []
    return Response.json(
      { error: { code: 'transfer_changed', message: 'That transfer changed.' } },
      { status: 409 },
    )
  })
  await wrapper.get('[aria-label="Not a transfer: Demo 1 to Savings"]').trigger('click')
  await vi.waitFor(() => {
    expect(document.activeElement?.textContent).toBe('That transfer changed.')
  })
  expect(wrapper.get('[role="alert"]').text()).toBe('That transfer changed.')
  expect(wrapper.get('[role="status"]').text()).toBe('')
  expect(headings()).toEqual([])
})

it('takes one decision at a time', async () => {
  let answer: (response: Response) => void = () => undefined
  const { wrapper, posts } = await open(
    () => new Promise<Response>((resolve) => (answer = resolve)),
  )
  const confirm = wrapper.get('[aria-label="Confirm Demo 1 to Savings"]')
  await confirm.trigger('click')
  await flushPromises()
  // Those that open a sheet stay focusable.
  const off = (b: { attributes: (name: string) => string | undefined }) =>
    b.attributes('disabled') !== undefined || b.attributes('aria-disabled') === 'true'
  expect(wrapper.findAll('button').every(off)).toBe(true)
  expect(posts).toEqual(['/api/v1/transfers/1/confirm'])
  answer(new Response(null, { status: 204 }))
  await vi.waitFor(() => {
    expect(wrapper.findAll('button').some((b) => b.attributes('disabled') === undefined)).toBe(true)
  })
})

it.each([
  ['Transfer to…', 'transfer', 'Demo fund', { transfer_account: 'Demo fund' }],
  ['Pick a category:', 'category', 'Groceries', { category: 'Groceries' }],
])('resolves a lone leg with %s', async (button, path, choice, answer) => {
  const { wrapper, posts } = await open((list) => {
    list.lone = list.lone.slice(1)
    return Response.json({
      split: false,
      transfer_account: null,
      category: null,
      amount_minor: -700,
      ...answer,
    })
  })
  // jsdom has no scrolling; the category picker scrolls to what's picked.
  Element.prototype.scrollIntoView = () => undefined
  await wrapper.get(`[aria-label="${button} Lone 71"]`).trigger('click')
  await flushPromises()
  const offered = [
    ...document.querySelectorAll<HTMLElement>('[role="dialog"] li button, [role="option"]'),
  ]
  // Only the account that holds balances only.
  expect(offered.map((b) => b.textContent.trim())).toEqual([choice])
  offered[0]?.click()
  await vi.waitFor(() => {
    expect(posts).toEqual([`/api/v1/transactions/71/${path}`])
    expect(document.activeElement?.textContent).toBe('Lone 72')
  })
  const said = path === 'transfer' ? 'Transfer to Demo fund' : 'Groceries'
  expect(wrapper.get('[role="status"]').text()).toBe(`Lone 71: ${said}.`)
})
