import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { enableAutoUnmount, flushPromises, mount, RouterLinkStub } from '@vue/test-utils'
import { afterEach, expect, it, vi } from 'vitest'
import type { Accuracy } from '@/api/accuracy'
import AccuracyView from './AccuracyView.vue'

enableAutoUnmount(afterEach)
afterEach(() => {
  vi.unstubAllGlobals()
})

const numbers: Accuracy = {
  recent: { applied: 100, changed: 3 },
  recent_rule: { applied: 0, changed: 0 },
  recent_history: { applied: 100, changed: 3 },
  warning: true,
  history_suggestions: { shown: 4, picked: 3 },
  classifier_suggestions: { shown: 10, picked: 4 },
  months: [
    { month: '2026-09', applied: 50, changed: 0 },
    { month: '2026-10', applied: 50, changed: 3 },
  ],
}

async function open(answer: () => Response) {
  vi.stubGlobal('fetch', (request: Request) =>
    Promise.resolve(
      new URL(request.url).pathname === '/api/v1/categorizer-accuracy'
        ? answer()
        : Response.json({ error: { code: 'x', message: 'x' } }, { status: 404 }),
    ),
  )
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const view = mount(AccuracyView, {
    global: {
      plugins: [[VueQueryPlugin, { queryClient }]],
      stubs: { RouterLink: RouterLinkStub },
    },
  })
  await flushPromises()
  return view
}

it('says how much was changed by layer, how often suggestions were picked, and warns', async () => {
  const view = await open(() => Response.json(numbers))
  expect(view.get('[role="status"]').text()).toContain('More than 2%')
  const lines = view.findAll('section dl > div').map((line) => line.text().replace(/\s+/g, ' '))
  expect(lines).toEqual([
    'By rulesNone categorized',
    'By payee history3% (3 of 100)',
    'From payee history75% (3 of 4)',
    'From the classifier40% (4 of 10)',
  ])
})

it('shows a month’s numbers on its point, and all of them in the table', async () => {
  const view = await open(() => Response.json(numbers))
  const points = view.findAll('figure button')
  expect(points.map((point) => point.attributes('aria-label'))).toEqual([
    'Sep 2026: 100%, 50 of 50 not changed',
    'Oct 2026: 94%, 47 of 50 not changed',
  ])
  await points[1]?.trigger('focus')
  expect(view.get('figure > p').text()).toBe('Oct 2026: 94%, 47 of 50 not changed')
  await points[1]?.trigger('blur')
  expect(view.get('figure > p').text()).toBe('Pick a point for its numbers.')
  expect(view.findAll('tbody tr').map((row) => row.text())).toEqual([
    'Oct 202650394%',
    'Sep 2026500100%',
  ])
})

it('doesn’t warn when all is well, and says when there’s nothing yet', async () => {
  const none = { applied: 0, changed: 0 }
  const view = await open(() =>
    Response.json({ ...numbers, recent: none, recent_history: none, warning: false, months: [] }),
  )
  expect(view.find('[role="status"]').exists()).toBe(false)
  expect(view.text()).toContain('hasn’t categorized anything on its own yet')
})

it('says why it can’t', async () => {
  const view = await open(() =>
    Response.json({ error: { code: 'internal', message: 'It broke.' } }, { status: 500 }),
  )
  expect(view.get('[role="alert"]').text()).toBe('It broke.')
})
