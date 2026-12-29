import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { DOMWrapper, enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { Budget } from '@/api/budgets'
import BudgetSheet from '@/components/BudgetSheet.vue'
import type { BudgetFor } from '@/lib/budgets'
import BudgetsView from './BudgetsView.vue'

const category = (id: number, name: string, hidden = false) => ({
  id,
  name,
  hidden,
  uncategorized_count: 0,
})
const groups = [
  {
    id: 1,
    name: 'Food',
    kind: 'expense',
    hidden: false,
    icon: null,
    categories: [category(7, 'Groceries'), category(8, 'Restaurants'), category(9, 'Old', true)],
  },
  { id: 2, name: 'Pay', kind: 'income', hidden: false, icon: null, categories: [] },
]

const budget = (id: number, minor: number, extra: Partial<Budget> = {}): Budget => ({
  id,
  category_id: null,
  group_id: 1,
  period_months: 1,
  start_month: '2027-01',
  repeats: true,
  archived_month: null,
  targets: [{ window_start: '2027-01', target_minor: minor }],
  overrides: [],
  ...extra,
})

let budgets: Budget[]
let warnings: object[]
let sent: { method: string; path: string; body: unknown }[]
let answer: (method: string) => Response
let server: (request: Request) => Promise<Response>

enableAutoUnmount(afterEach)

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['Date'], now: new Date('2027-03-10T12:00:00Z') })
  budgets = []
  warnings = []
  sent = []
  answer = (method) =>
    method === 'DELETE'
      ? new Response(null, { status: 204 })
      : Response.json({ id: 1, cap_warning: null }, { status: method === 'POST' ? 201 : 200 })
  vi.stubGlobal(
    'fetch',
    (server = vi.fn(async (request: Request) => {
      const { pathname } = new URL(request.url)
      if (request.method !== 'GET') {
        const text = await request.text()
        sent.push({
          method: request.method,
          path: pathname,
          body: text ? (JSON.parse(text) as unknown) : null,
        })
        return answer(request.method)
      }
      if (pathname === '/api/v1/budgets') {
        return Response.json({ month: '2027-03', budgets, cap_warnings: warnings })
      }
      if (pathname === '/api/v1/categories') return Response.json({ groups })
      if (pathname === '/api/v1/household') {
        return Response.json({ currency: 'USD', timezone: 'UTC' })
      }
      return Response.json({ display_locale: 'en-US', week_start: null })
    })),
  )
})

afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

const plugins = () => [
  [
    VueQueryPlugin,
    { queryClient: new QueryClient({ defaultOptions: { queries: { retry: false } } }) },
  ] as const,
]

async function show() {
  const view = mount(BudgetsView, {
    global: { plugins: plugins() as never },
    attachTo: document.body,
  })
  await flushPromises()
  return view
}

/** The sheet is portalled to the body. */
const page = () => new DOMWrapper(document.body)
const dialog = () => page().get('[role="dialog"]')
const button = (name: string) => {
  // A button with a label goes by it, any other by its words.
  const found = page()
    .findAll('button')
    .find((b) => (b.attributes('aria-label') ?? b.text()) === name)
  if (!found) throw new Error(`no button ${name}`)
  return found
}
async function click(name: string) {
  await button(name).trigger('click')
  await flushPromises()
  await flushPromises()
}
async function submit() {
  await dialog().get('form').trigger('submit')
  await flushPromises()
}

describe('Settings › Budgets', () => {
  it('says when there are none, and adds one', async () => {
    const view = await show()
    expect(view.text()).toContain('No budgets yet.')

    await click('Add budget')
    await submit()
    expect(dialog().text()).toContain('Choose a group or a category.')
    expect(sent).toEqual([])

    // Expense groups only, hidden categories left out.
    const offered = dialog()
      .findAll('option')
      .map((o) => o.text())
    expect(offered).toContain('Food (whole group)')
    expect(offered).not.toContain('Old')
    expect(offered).not.toContain('Pay (whole group)')

    await dialog().get('#budget-subject').setValue('category:7')
    await dialog().get('#budget-amount').setValue('120')
    await dialog().get('input[value="months"]').setValue()
    await dialog().get('#budget-start').setValue('2027-02')
    expect(dialog().get('[data-testid="windows"]').text()).toMatch(/Feb\s–\sApr 2027/)
    expect(dialog().text()).toContain('For the whole 3 months')
    await dialog().findAll('input[name="budget-repeats"]')[1]?.setValue()
    expect(dialog().get('[data-testid="windows"]').text()).toMatch(/^Only Feb\s–\sApr 2027\.$/)
    await submit()

    expect(sent).toEqual([
      {
        method: 'POST',
        path: '/api/v1/budgets',
        body: {
          category_id: 7,
          target_minor: 12000,
          period_months: 3,
          start_month: '2027-02',
          repeats: false,
        },
      },
    ])
    expect(page().find('[role="dialog"]').exists()).toBe(false)
    expect(view.text()).toContain('Saved.')
  })

  it('lists active budgets in the categories’ order', async () => {
    budgets = [
      budget(1, 5000, { category_id: 8 }),
      budget(2, 30000, { category_id: 7, period_months: 3, start_month: '2027-02' }),
      budget(3, 60000),
      budget(4, 1, { archived_month: '2027-01' }),
      budget(5, 700, { category_id: 9, start_month: '2027-06' }),
      budget(6, 800, { category_id: 99, repeats: false }),
    ]
    const view = await show()
    const rows = view.findAll('ul[aria-label="Budgets"] > li').map((li) => li.text())
    expect(rows).toHaveLength(5)
    expect(rows[0]).toContain('Whole group')
    expect(rows[0]).toContain('$600.00')
    expect(rows[1]).toMatch(/Groceries.*Every 3 months · Feb\s–\sApr 2027/s)
    expect(rows[2]).toContain('Restaurants')
    expect(rows[3]).toContain('Starts Jun 2027')
    expect(rows[4]).toContain('A category')
    expect(rows[4]).toContain('Ended Jan 2027')
  })

  it('warns that the limits are over the cap, and still saves', async () => {
    budgets = [budget(1, 10000), budget(2, 4000, { category_id: 8 })]
    warnings = [
      { group_id: 1, month: '2027-03', group_target_minor: 100, categories_target_minor: 200 },
    ]
    answer = () =>
      Response.json(
        {
          id: 3,
          cap_warning: {
            group_id: 1,
            month: '2027-03',
            group_target_minor: 10000,
            categories_target_minor: 11000,
          },
        },
        { status: 201 },
      )
    const view = await show()
    expect(view.get('ul[aria-label="Cap warnings"]').text()).toContain('more than its $1.00 cap')

    await click('Add budget')
    await dialog().get('#budget-subject').setValue('category:7')
    const warning = () => dialog().get('aside [role="status"]').text()
    expect(warning()).toBe('')
    await dialog().get('#budget-amount').setValue('70')
    expect(warning()).toContain('You can still save.')
    expect(dialog().get('aside').text()).toContain('Restaurants')
    await submit()

    expect(sent).toHaveLength(1)
    expect(view.text()).toContain(
      "Saved. Food's category limits add up to $110.00, more than its $100.00 cap, in Mar 2027.",
    )
  })

  it('changes one from now on or for one window', async () => {
    budgets = [budget(1, 10000, { overrides: [{ window_start: '2027-04', target_minor: 500 }] })]
    await show()

    await click('Change Food, Whole group')
    const amount = () => (dialog().get('#budget-amount').element as HTMLInputElement).value
    expect(dialog().text()).toContain('Food (whole group)')
    expect(amount()).toBe('100.00')
    await dialog().get('#budget-window').setValue('2027-04')
    expect(amount()).toBe('5.00')
    await dialog().get('#budget-window').setValue('2027-03')
    await submit()
    expect(dialog().text()).toContain('Choose which windows the amount is for.')

    // What's typed outlasts another window.
    await dialog().get('#budget-amount').setValue('80')
    await dialog().get('#budget-window').setValue('2027-05')
    expect(amount()).toBe('80')
    await dialog().get('input[value="this_window"]').setValue()
    await submit()

    await click('Change Food, Whole group')
    await dialog().get('input[value="from_now_on"]').setValue()
    expect(dialog().text()).toContain('Replaces amounts set to start later.')
    await submit()

    expect(sent.map((s) => [s.method, s.path, s.body])).toEqual([
      [
        'PUT',
        '/api/v1/budgets/1',
        { applies_to: 'this_window', window_start: '2027-05', target_minor: 8000 },
      ],
      [
        'PUT',
        '/api/v1/budgets/1',
        { applies_to: 'from_now_on', window_start: '2027-03', target_minor: 10000 },
      ],
    ])
  })

  it('asks nothing about windows for a one-time budget', async () => {
    budgets = [budget(1, 10000, { repeats: false })]
    await show()
    await click('Change Food, Whole group')
    expect(dialog().find('input[name="budget-scope"]').exists()).toBe(false)
    expect(dialog().find('#budget-window').exists()).toBe(false)
    await submit()
    expect(sent[0]?.body).toEqual({
      applies_to: 'from_now_on',
      window_start: '2027-01',
      target_minor: 10000,
    })
  })

  it('shows why a save was refused, and keeps the form', async () => {
    answer = () =>
      Response.json(
        {
          error: {
            code: 'validation_failed',
            message: 'Check the budget.',
            fields: { start_month: 'Not that one.' },
          },
        },
        { status: 422 },
      )
    await show()
    await click('Add budget')
    await dialog().get('#budget-subject').setValue('group:1')
    await dialog().get('#budget-amount').setValue('1')
    await submit()
    expect(dialog().text()).toContain('Check the budget.')
    expect(dialog().text()).toContain('Not that one.')

    await click('Cancel')
    expect(page().find('[role="dialog"]').exists()).toBe(false)
  })

  it('removes one after asking', async () => {
    budgets = [budget(1, 10000)]
    const view = await show()
    await click('Remove Food, Whole group')
    expect(view.get('[role="alertdialog"]').text()).toContain(
      'past months and the window under way',
    )
    await click('Cancel')
    expect(view.find('[role="alertdialog"]').exists()).toBe(false)

    answer = () =>
      Response.json(
        { error: { code: 'not_found', message: "There's no such budget." } },
        { status: 404 },
      )
    await click('Remove Food, Whole group')
    await click('Remove')
    await vi.waitFor(() => {
      expect(view.get('[role="alertdialog"]').text()).toContain("There's no such budget.")
    })

    answer = () => new Response(null, { status: 204 })
    await click('Remove')
    expect(sent.at(-1)).toMatchObject({ method: 'DELETE', path: '/api/v1/budgets/1' })
    expect(view.text()).toContain('Removed the Food budget.')
  })
})

describe('the form opened elsewhere', () => {
  let sheetView: ReturnType<typeof mount>
  async function open(openFor: BudgetFor) {
    sheetView = mount(BudgetSheet, {
      props: { openFor, month: '2027-04' },
      global: { plugins: plugins() as never },
      attachTo: document.body,
    })
    await flushPromises()
    return dialog()
  }

  it('changes the budget of a group or category that has one', async () => {
    budgets = [budget(1, 10000, { category_id: 7 })]
    const sheet = await open({ kind: 'category', id: 7 })
    expect(sheet.get('form').attributes('aria-label')).toBe('Change budget')
    expect(sheet.get('dl').text()).toContain('Groceries')
  })

  it('adds one for a category without, hidden ones too', async () => {
    const sheet = await open({ kind: 'category', id: 9 })
    expect(sheet.get('form').attributes('aria-label')).toBe('New budget')
    expect((sheet.get('#budget-subject').element as HTMLSelectElement).value).toBe('category:9')
    expect((sheet.get('#budget-start').element as HTMLSelectElement).value).toBe('2027-04')
  })

  it('can be closed when there’s nothing to fill in', async () => {
    await open({ kind: 'budget', id: 5 })
    await click('Close')
    expect(sheetView.emitted('close')).toHaveLength(1)
  })

  it.each([
    [1, 'This budget was removed.'],
    [5, "There's no such budget."],
  ])('says budget %i can’t be changed', async (id, why) => {
    budgets = [budget(1, 1, { archived_month: '2027-01' })]
    expect((await open({ kind: 'budget', id })).text()).toContain(why)
  })
})

describe('a save that fails or lands late', () => {
  const typeNew = async () => {
    await click('Add budget')
    await dialog().get('#budget-subject').setValue('group:1')
    await dialog().get('#budget-amount').setValue('42')
  }
  const amount = () => (dialog().get('#budget-amount').element as HTMLInputElement).value

  it('keeps what was typed when the save and the reload both fail', async () => {
    await show()
    await typeNew()
    vi.stubGlobal(
      'fetch',
      vi.fn(() => Promise.reject(new TypeError('offline'))),
    )
    await submit()
    await vi.waitFor(() => {
      expect(dialog().text()).toContain("Can't reach the server.")
    })
    expect(amount()).toBe('42')
  })

  it.each([201, 422])(
    'leaves a later form alone when an earlier save lands (%i)',
    async (status) => {
      let land: () => void = () => undefined
      const late = new Promise<void>((resolve) => (land = resolve))
      vi.stubGlobal('fetch', async (request: Request) => {
        if (request.method === 'POST') await late
        return server(request)
      })
      answer = () =>
        Response.json(
          status === 201
            ? { id: 1, cap_warning: null }
            : { error: { code: 'validation_failed', message: 'Too late.', fields: {} } },
          { status },
        )
      await show()
      await typeNew()
      await submit()
      await click('Close')
      await typeNew()
      land()
      await flushPromises()
      await flushPromises()
      expect(amount()).toBe('42')
      expect(dialog().text()).not.toContain('Too late.')
    },
  )

  it('drops the server’s last word on the next save, and goes to what’s wrong', async () => {
    answer = () =>
      Response.json({ error: { code: 'budget_overlap', message: 'Taken.' } }, { status: 409 })
    await show()
    await typeNew()
    await submit()
    expect(dialog().text()).toContain('Taken.')
    await dialog().get('#budget-amount').setValue('')
    await submit()
    expect(dialog().text()).not.toContain('Taken.')
    expect(dialog().text()).toContain('Enter zero or more')
    expect(document.activeElement?.id).toBe('budget-amount')
  })
})
