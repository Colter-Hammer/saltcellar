import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { flushPromises, mount } from '@vue/test-utils'
import { afterEach, expect, it, vi } from 'vitest'
import type { Transfer } from '@/api/transfers'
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

/** The screen over three candidates; `decide` answers a POST and may change what's listed. */
async function open(decide: (list: { candidates: Transfer[] }) => Response | Promise<Response>) {
  const list = { candidates: [1, 2, 3].map(transfer), matched: [] as Transfer[] }
  const posts: string[] = []
  vi.stubGlobal(
    'fetch',
    vi.fn((request: Request) => {
      const { pathname } = new URL(request.url)
      if (request.method === 'POST') {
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
  const headings = () => wrapper.findAll('h3').map((h) => h.text())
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
  expect(wrapper.findAll('button').every((b) => b.attributes('disabled') !== undefined)).toBe(true)
  expect(posts).toEqual(['/api/v1/transfers/1/confirm'])
  answer(new Response(null, { status: 204 }))
  await vi.waitFor(() => {
    expect(wrapper.findAll('button').some((b) => b.attributes('disabled') === undefined)).toBe(true)
  })
})
