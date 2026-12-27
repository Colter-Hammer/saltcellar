import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { flushPromises, mount } from '@vue/test-utils'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { RuleSuggestion } from '@/api/ruleSuggestions'
import RulesSection from './RulesSection.vue'

beforeEach(() => {
  // jsdom has no layout to scroll.
  Element.prototype.scrollIntoView = () => undefined
})
afterEach(() => {
  vi.unstubAllGlobals()
  document.body.innerHTML = ''
})

/** What the rules say was done; the suggestions have a line of their own. */
const STATUS = '[aria-labelledby="rules-heading"] [role="status"]'

const refusal = (status: number, message: string) =>
  Response.json({ error: { code: 'refused', message } }, { status })

/** The section with two fake rules; `change` answers a change, and may take rules away. */
async function show(
  change: (request: Request, rules: { id: number }[]) => Response | Promise<Response>,
  past: () => Response = () => Response.json({ transactions: 0 }),
  suggestions: RuleSuggestion[] = [],
) {
  const rules = ['Rule A', 'Rule B'].map((name, index) => ({
    id: index + 1,
    name,
    enabled: true,
    conditions: [{ type: 'money_out' }],
    actions: [{ type: 'send_to_review' }],
  }))
  const lists: Record<string, unknown> = {
    '/api/v1/rules': { rules },
    '/api/v1/rule-suggestions': { suggestions },
    '/api/v1/payees': { payees: [{ id: 1, name: 'Demo Club', review_mode: 'always' }] },
    '/api/v1/accounts': { accounts: [] },
    '/api/v1/categories': { groups: [] },
    '/api/v1/tags': { tags: [] },
    '/api/v1/household': { currency: 'USD', timezone: 'America/Chicago' },
    '/api/v1/profile': { display_locale: 'en-US', week_start: 0 },
  }
  vi.stubGlobal(
    'fetch',
    vi.fn((request: Request) => {
      if (request.method !== 'GET') return Promise.resolve(change(request, rules))
      const { pathname } = new URL(request.url)
      return Promise.resolve(pathname.endsWith('/past') ? past() : Response.json(lists[pathname]))
    }),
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
    expect(section.get(STATUS).text()).toBe('Rule A was already deleted.')
  })
  await flushPromises()
  expect(document.activeElement).toBe(section.get(STATUS).element)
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

/** Opens Rule A's form and saves it as Rule C. */
async function saveRuleA(section: Awaited<ReturnType<typeof show>>) {
  await section.get('[aria-label="Edit Rule A"]').trigger('click')
  await section.get('form input[name="rule-name"]').setValue('Rule C')
  await section.get('form').trigger('submit')
}
const saves = () => new Response(null, { status: 204 })
const status = (section: Awaited<ReturnType<typeof show>>) => section.get(STATUS).text()

it('offers a saved rule for the past transactions, and says how many it changed', async () => {
  const sent: string[] = []
  const section = await show(
    async (request) => {
      sent.push(`${request.method} ${new URL(request.url).pathname}`)
      if (request.method === 'POST') return Response.json({ transactions: 3 })
      expect(await request.json()).toEqual({
        name: 'Rule C',
        conditions: [{ type: 'money_out' }],
        actions: [{ type: 'send_to_review' }],
      })
      return saves()
    },
    () => Response.json({ transactions: 2 }),
  )
  await saveRuleA(section)
  await vi.waitFor(() => {
    expect(section.text()).toContain('Saved Rule C. Apply to 2 past transactions?')
  })
  expect(section.find('form').exists()).toBe(false)
  expect(document.activeElement?.textContent).toContain('Apply to 2 past transactions?')
  expect(sent).toEqual(['PUT /api/v1/rules/1'])
  await section.get('[role="group"] button').trigger('click')
  await vi.waitFor(() => {
    expect(status(section)).toBe('Applied Rule C to 3 transactions.')
  })
  expect(sent.at(-1)).toBe('POST /api/v1/rules/1/past')
  expect(section.find('[role="group"]').exists()).toBe(false)
})

it('asks nothing when no past transaction would change', async () => {
  const section = await show(saves)
  await saveRuleA(section)
  await vi.waitFor(() => {
    expect(status(section)).toBe('Saved Rule C. It changes no past transactions.')
  })
  expect(section.find('[role="group"]').exists()).toBe(false)
})

it('says the rule was saved though counting failed', async () => {
  const section = await show(saves, () => refusal(500, 'Something broke.'))
  await saveRuleA(section)
  await vi.waitFor(() => {
    expect(status(section)).toBe(
      'Saved Rule C, but its past transactions couldn’t be counted. Something broke.',
    )
  })
})

it('keeps the question, with why, when applying fails, until it’s put away', async () => {
  const section = await show(
    (request) => (request.method === 'POST' ? refusal(500, 'Something broke.') : saves()),
    () => Response.json({ transactions: 1 }),
  )
  await saveRuleA(section)
  await vi.waitFor(() => {
    expect(section.text()).toContain('Apply to 1 past transaction?')
  })
  const [apply, notNow] = section.findAll('[role="group"] button')
  await apply?.trigger('click')
  await vi.waitFor(() => {
    expect(section.get('[role="group"] [role="alert"]').text()).toBe('Something broke.')
  })
  await notNow?.trigger('click')
  expect(section.find('[role="group"]').exists()).toBe(false)
  expect(status(section)).toBe('Saved Rule C.')
})

it('keeps the form, with what’s wrong, when the rule is refused', async () => {
  const section = await show(() =>
    Response.json(
      {
        error: {
          code: 'validation_failed',
          message: 'Check the rule.',
          fields: { actions: 'There’s no such tag.' },
        },
      },
      { status: 422 },
    ),
  )
  await section.get('[aria-label="Edit Rule A"]').trigger('click')
  await section.get('form input[name="rule-name"]').setValue(' ')
  await section.get('form').trigger('submit')
  expect(section.get('#rule-name-error').text()).toBe('Enter a name.')
  await section.get('form input[name="rule-name"]').setValue('Rule C')
  await section.get('form').trigger('submit')
  await vi.waitFor(() => {
    expect(section.get('#rule-actions-error').text()).toBe('There’s no such tag.')
  })
  expect(section.get('form [role="alert"]').text()).toBe('Check the rule.')
  // Put away, focus goes back to where it was opened.
  await section.get('form button[type="submit"] + button').trigger('click')
  await flushPromises()
  expect(document.activeElement?.getAttribute('aria-label')).toBe('Edit Rule A')
})

it('adds and removes conditions and actions', async () => {
  const section = await show(saves)
  await section
    .findAll('button')
    .find((button) => button.text() === 'New rule')
    ?.trigger('click')
  const add = async (what: string) => {
    await section
      .findAll('form button')
      .find((button) => button.text() === what)
      ?.trigger('click')
    await flushPromises()
  }
  const kinds = (list: string) =>
    section
      .findAll(`[data-kind="${list}"]`)
      .map((kind) => (kind.element as HTMLSelectElement).value)
  await add('Add action')
  await add('Add condition')
  expect(kinds('actions')).toEqual(['set_category', 'rename_payee'])
  expect(kinds('conditions')).toEqual(['payee_is', 'payee_is'])
  expect(document.activeElement?.getAttribute('aria-label')).toBe('Condition 2')
  await section.get('[aria-label="Remove action 1"]').trigger('click')
  expect(kinds('actions')).toEqual(['rename_payee'])
  expect(section.get('[aria-label="Remove action 1"]').attributes('disabled')).toBeDefined()
})

it('starts nothing else while a save or an apply is on its way', async () => {
  const answers: ((response: Response) => void)[] = []
  const section = await show(
    () => new Promise((resolve) => answers.push(resolve)),
    () => Response.json({ transactions: 2 }),
  )
  await saveRuleA(section)
  await vi.waitFor(() => {
    expect(answers).toHaveLength(1)
  })
  expect(section.get('form button[type="submit"] + button').attributes('disabled')).toBeDefined()
  answers[0]?.(saves())
  await vi.waitFor(() => {
    expect(section.find('[role="group"]').exists()).toBe(true)
  })
  await section.get('[role="group"] button').trigger('click')
  await vi.waitFor(() => {
    expect(answers).toHaveLength(2)
  })
  const controls = section.findAll('button, input')
  expect(controls.length).toBeGreaterThan(6)
  expect(controls.filter((control) => control.attributes('disabled') === undefined)).toEqual([])
  answers[1]?.(Response.json({ transactions: 2 }))
  await vi.waitFor(() => {
    expect(status(section)).toBe('Applied Rule C to 2 transactions.')
  })
  expect(section.get('[aria-label="Edit Rule A"]').attributes('disabled')).toBeUndefined()
})

describe('the suggested rules', () => {
  const suggestion = (): RuleSuggestion => ({
    id: 4,
    payee_id: 1,
    conditions: [{ type: 'payee_is', payee_id: 1 }],
    actions: [{ type: 'send_to_review' }],
    drops_always_review: true,
  })
  const LIST = '[aria-labelledby="suggested-rules-heading"]'

  it('opens one’s rule filled in, and saves it', async () => {
    const sent: string[] = []
    const waiting = [suggestion()]
    const section = await show(
      (request) => {
        sent.push(`${request.method} ${new URL(request.url).pathname}`)
        waiting.pop()
        return Response.json({ id: 9 }, { status: 201 })
      },
      undefined,
      waiting,
    )
    expect(section.get(LIST).text()).toContain('If payee is Demo Club')
    expect(section.get(LIST).text()).toContain('Accepting also stops always reviewing this payee')
    await section.get(`${LIST} button`).trigger('click')
    expect(section.get<HTMLInputElement>('input[name="rule-name"]').element.value).toBe('Demo Club')
    expect(section.get('form').text()).toContain('Saving also stops always reviewing')
    expect(section.get(`${LIST} button`).attributes('disabled')).toBeDefined()

    // Put away, focus goes back to its Accept.
    await section.get('form button[type="submit"] + button').trigger('click')
    await flushPromises()
    expect(document.activeElement).toBe(section.get(`${LIST} button`).element)

    await section.get(`${LIST} button`).trigger('click')
    await section.get('form').trigger('submit')
    await vi.waitFor(() => {
      expect(status(section)).toBe('Saved Demo Club. It changes no past transactions.')
    })
    expect(sent).toEqual(['POST /api/v1/rule-suggestions/4/accept'])
    expect(section.get(LIST).text()).toContain('No suggestions yet.')
  })

  it('dismisses one, or says why not', async () => {
    const waiting = [suggestion()]
    let refuse = true
    const section = await show(
      () => {
        if (refuse) return refusal(500, 'Something broke.')
        waiting.pop()
        return new Response(null, { status: 204 })
      },
      undefined,
      waiting,
    )
    const dismiss = () => section.get(`${LIST} button + button`).trigger('click')
    await dismiss()
    await vi.waitFor(() => {
      expect(section.get(`${LIST} [role="alert"]`).text()).toBe('Something broke.')
    })
    refuse = false
    await dismiss()
    await vi.waitFor(() => {
      expect(section.get(`${LIST} [role="status"]`).text()).toBe('Suggestion dismissed.')
    })
    expect(section.get(LIST).text()).toContain('No suggestions yet.')
    expect(document.activeElement).toBe(section.get(`${LIST} [role="status"]`).element)
  })
})
