import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createMemoryHistory } from 'vue-router'
import App from './App.vue'
import type { Account } from './api/accounts'
import type { RecheckPayee } from './api/historyRecheck'
import type { ImportBatch } from './api/imports'
import type { Payee } from './api/payees'
import type { RuleSuggestion } from './api/ruleSuggestions'
import type { Transaction } from './api/transactions'
import { call, client } from './api/client'
import { createAppRouter } from './router'

/** What the fake server knows; each test starts from a finished setup, logged in. */
interface FakeServer {
  setupDone: boolean
  /** Whether the browser's session cookie is live. */
  loggedIn: boolean
  /** Failed log-ins in a row: the fifth pauses the next. */
  failures: number
  /** The setup code it printed when it started. */
  code: string
  /** What `POST /api/v1/setup` was sent. */
  finishedWith?: unknown
  /** Field errors it answers `POST /api/v1/setup` with, beside the password checks. */
  refuse?: Record<string, string>
  /** The login's password: the one setup chose, until it's changed or reset. */
  password: string
  /** The login's saved locale and week start. */
  locale: string | null
  weekStart: number | null
  /** The login's saved palette id. */
  palette: string | null
  /** Who the profile says is logged in. */
  username: string
  /** The reset link's token that still works, if any. */
  resetToken?: string | undefined
  /** The category groups, as `GET /api/v1/categories` lists them. */
  groups: { id: number; name: string; kind: string; hidden: boolean; categories: unknown[] }[]
  /** The accounts, as `GET /api/v1/accounts` lists them. */
  accounts: Account[]
  /** The transactions in full, newest first; `GET /api/v1/transactions` pages them by 2. */
  transactions: Transaction[]
  /** The search and filters `GET /api/v1/transactions` was last asked for. */
  listedWith?: Record<string, string>
  /** The undecided rows by their Actual category: the transactions' ids. */
  undecided: { actual_category: string; ids: number[] }[]
  /** The transactions waiting in Review: their ids. */
  reviewing: number[]
  /** The payees, as `GET /api/v1/payees` lists them; a transaction has the one of its name. */
  payees: Payee[]
  /** What `GET /api/v1/history-recheck` finds. */
  slips: RecheckPayee[]
  /** The rules the app proposes, as `GET /api/v1/rule-suggestions` lists them. */
  ruleSuggestions: RuleSuggestion[]
  /** The suggestion the next category picked brings, if any. */
  brings?: RuleSuggestion | undefined
  /** The rules made of suggestions. */
  accepted: unknown[]
  /** What Review suggests for each of them. */
  suggestions: { category_id: number; category: string; confidence: number }[]
  /** What each `POST /api/v1/undecided/move`, `PUT …/category` and `PUT …/transfer` was sent. */
  decided: {
    actual_category?: string
    id?: number
    category_id?: number
    account_id?: number
  }[]
  /** What each `PATCH /api/v1/transactions/{id}` was sent. */
  edits: Record<string, unknown>[]
  /** The import batches, as `GET /api/v1/imports` lists them. */
  batches: ImportBatch[]
  /** How many rows of the batches were edited since: Undo asks first while it's not 0. */
  edited: number
  /** What each `POST /api/v1/imports/{id}/undo` was sent. */
  undone: { id: number; confirm: boolean }[]
  /** The bank connection, as `GET /api/v1/bank-connection` shows it. */
  bank: {
    keySet: boolean
    connection: {
      label: string
      status: string
      paused: boolean
      last_sync: { added: number; updated: number; finished_at: string; error: null } | null
      banks: Record<string, unknown>[]
    } | null
    /** The setup tokens `PUT /api/v1/bank-connection` was sent. */
    claimed: string[]
    /** How many times `POST /api/v1/bank-connection/sync` was sent. */
    synced: number
    /** How many times `DELETE /api/v1/bank-connection` was sent. */
    disconnected: number
    /** How many times `POST /api/v1/bank-connection/sync-after-reconnect` was sent. */
    reconnected: number
  }
}

let server: FakeServer

const SETUP_CODE = 'ABCD-EFGH'
const PASSWORD = 'correct horse battery'

function error(status: number, code: string, message: string) {
  return Response.json({ error: { code, message } }, { status })
}

async function answer(request: Request): Promise<Response> {
  const path = new URL(request.url).pathname
  if (path === '/api/v1/health') return Response.json({ status: 'ok' })
  if (path === '/api/v1/session') return session(request)
  if (path === '/api/v1/sessions' && request.method === 'DELETE') {
    server.loggedIn = false
    return new Response(null, { status: 204 })
  }
  if (path.startsWith('/api/v1/profile')) return profile(request, path)
  if (path.startsWith('/api/v1/password-reset')) return reset(request, path)
  if (path.startsWith('/api/v1/categor')) return categories(request, path)
  if (path.startsWith('/api/v1/accounts') && !server.loggedIn) {
    return error(401, 'login_required', 'Log in to continue.')
  }
  if (path === '/api/v1/accounts') return Response.json({ accounts: server.accounts })
  if (path.startsWith('/api/v1/accounts/')) {
    const found = server.accounts.find((a) => `/api/v1/accounts/${String(a.id)}` === path)
    return found ? Response.json(found) : error(404, 'not_found', "There's no such account.")
  }
  if (path === '/api/v1/bank-connection') return bank(request)
  if (path === '/api/v1/bank-connection/sync') return syncNow()
  if (path === '/api/v1/bank-connection/sync-after-reconnect') {
    server.bank.reconnected += 1
    return syncNow(false)
  }
  if (path.startsWith('/api/v1/undecided')) return undecided(request, path)
  if (path.startsWith('/api/v1/imports') && !path.startsWith('/api/v1/imports/actual')) {
    return imports(request, path)
  }
  if (path === '/api/v1/history-recheck') return Response.json({ payees: server.slips })
  if (path === '/api/v1/payees') return Response.json({ payees: server.payees })
  if (path.startsWith('/api/v1/payees/')) return payees(request, path)
  if (path.startsWith('/api/v1/transactions')) return transactions(request, path)
  if (path.startsWith('/api/v1/review')) return review(request, path)
  const settling = /^\/api\/v1\/rule-suggestions\/(\d+)\/(accept|dismiss)$/.exec(path)
  if (settling !== null) {
    const waiting = server.ruleSuggestions
    server.ruleSuggestions = waiting.filter(({ id }) => id !== Number(settling[1]))
    if (server.ruleSuggestions.length === waiting.length) {
      return error(404, 'not_found', "This suggestion isn't waiting anymore.")
    }
    if (settling[2] === 'dismiss') {
      if (server.brings) server.ruleSuggestions.push(server.brings)
      server.brings = undefined
      return new Response(null, { status: 204 })
    }
    server.accepted.push(await request.json())
    return Response.json({ id: 9 }, { status: 201 })
  }
  if (path === '/api/v1/rules') return Response.json({ rules: [] })
  if (path === '/api/v1/rules/9/past') return Response.json({ transactions: 0 })
  if (path === '/api/v1/rule-suggestions') {
    return Response.json({ suggestions: server.ruleSuggestions })
  }
  if (path === '/api/v1/tags') {
    return Response.json({
      tags: [
        { id: 1, name: 'trip' },
        { id: 2, name: 'gift' },
      ],
    })
  }
  if (path === '/api/v1/setup' && request.method === 'POST') {
    const body = (await request.json()) as Record<string, string>
    if (body.code !== server.code) {
      return error(
        403,
        'setup_code_wrong',
        "That isn't the setup code. Copy it from the app's log.",
      )
    }
    const fields: Record<string, string> = {}
    if ((body.password ?? '').length < 12) fields.password = 'Use at least 12 characters.'
    else if (body.password !== body.password_again)
      fields.password_again = "The passwords don't match."
    Object.assign(fields, server.refuse)
    if (Object.keys(fields).length > 0) {
      return Response.json(
        {
          error: { code: 'validation_failed', message: 'Some details need another look.', fields },
        },
        { status: 422 },
      )
    }
    server.finishedWith = body
    server.setupDone = true
    server.loggedIn = true
    return new Response(null, { status: 204 })
  }
  if (path === '/api/v1/setup') return Response.json({ done: server.setupDone })
  if (path === '/api/v1/household') {
    if (!server.loggedIn) return error(401, 'login_required', 'Log in to continue.')
    return Response.json({ currency: 'EUR', timezone: 'Europe/Berlin' })
  }
  if (path === '/api/v1/setup/currencies') return Response.json(['EUR', 'JPY', 'USD'])
  if (path === '/api/v1/setup/code') {
    const { code } = (await request.json()) as { code: string }
    if (code === server.code) return new Response(null, { status: 204 })
    return error(403, 'setup_code_wrong', "That isn't the setup code. Copy it from the app's log.")
  }
  return Response.json(
    { error: { code: 'not_found', message: "There's nothing at this address." } },
    { status: 404 },
  )
}

/** Sync now: a run that added two rows. */
function syncNow(counted = true): Response {
  if (counted) server.bank.synced += 1
  const run = {
    trigger: 'manual',
    started_at: '2026-10-28T09:00:00Z',
    finished_at: '2026-10-28T09:00:02Z',
    requests: 1,
    added: 2,
    updated: 0,
    error: null,
  }
  if (server.bank.connection) server.bank.connection.last_sync = run
  return Response.json(run)
}

async function bank(request: Request): Promise<Response> {
  if (!server.loggedIn) return error(401, 'login_required', 'Log in to continue.')
  const shown = () =>
    Response.json({
      secret_key_set: server.bank.keySet,
      connection: server.bank.connection,
      sync: {
        time: '06:13',
        keep_raw_responses: false,
        request_cap: 12,
        requests_left: 9,
        last_synced_at: null,
        cooldown_until: null,
        limit_until: null,
      },
    })
  if (request.method === 'DELETE') {
    server.bank.disconnected += 1
    server.bank.connection = null
    return new Response(null, { status: 204 })
  }
  if (request.method === 'PUT') {
    const { setup_token: token } = (await request.json()) as { setup_token: string }
    server.bank.claimed.push(token)
    if (!server.bank.keySet) {
      return error(409, 'secret_key_missing', 'Bank sync needs BUDGET_SECRET_KEY.')
    }
    if (token === 'nonsense')
      return invalid({ setup_token: "That doesn't look like a setup token." })
    if (token === 'used') return error(422, 'token_refused', "SimpleFIN didn't accept that token.")
    server.bank.connection = {
      label: 'SimpleFIN Bridge',
      status: 'ok',
      paused: false,
      last_sync: null,
      banks: [],
    }
  }
  return shown()
}

async function imports(request: Request, path: string): Promise<Response> {
  if (!server.loggedIn) return error(401, 'login_required', 'Log in to continue.')
  if (path === '/api/v1/imports') return Response.json({ batches: server.batches })
  const id = Number(/\/imports\/(\d+)\/undo$/.exec(path)?.[1])
  const batch = server.batches.find((b) => b.id === id)
  if (batch === undefined) return error(404, 'not_found', "There's no such import.")
  const { confirm } = (await request.json()) as { confirm: boolean }
  server.undone.push({ id, confirm })
  if (server.edited > 0 && !confirm) {
    return error(409, 'rows_edited', `${String(server.edited)} of its rows were edited.`)
  }
  batch.state = 'undone'
  return Response.json({ rows_deleted: 3, accounts_deleted: 1 })
}

/** A payee's review setting, or merging it into another. */
async function payees(request: Request, path: string): Promise<Response> {
  const id = Number(path.split('/')[4])
  const found = server.payees.find((payee) => payee.id === id)
  if (found === undefined) return error(404, 'not_found', "There's no such payee.")
  if (path.endsWith('/review-mode')) {
    Object.assign(found, await request.json())
    return new Response(null, { status: 204 })
  }
  const { into } = (await request.json()) as { into: number }
  const kept = server.payees.find((payee) => payee.id === into)
  const moved = server.transactions.filter((t) => t.payee === found.name)
  for (const transaction of moved) transaction.payee = kept?.name ?? null
  server.payees = server.payees.filter((payee) => payee !== found)
  return Response.json({ transactions: moved.length })
}

/** Review holds `server.reviewing`'s ids. */
function review(request: Request, path: string): Response {
  if (!server.loggedIn) return error(401, 'login_required', 'Log in to continue.')
  if (path.endsWith('/count')) return Response.json({ count: server.reviewing.length })
  const undone = /^\/api\/v1\/review\/(\d+)\/undo$/.exec(path)
  if (undone !== null && request.method === 'POST') {
    const id = Number(undone[1])
    server.reviewing.push(id)
    server.decided = server.decided.filter((decision) => decision.id !== id)
    server.ruleSuggestions = []
    return new Response(null, { status: 204 })
  }
  // Two on a page; the cursor is the index to start at.
  const start = Number(new URL(request.url).searchParams.get('after') ?? '0')
  const next = start + 2 < server.reviewing.length ? String(start + 2) : null
  return Response.json({
    items: server.transactions
      .filter(({ id }) => server.reviewing.includes(id))
      .map((transaction) => ({
        transaction,
        payee_id: server.payees.find(({ name }) => name === transaction.payee)?.id ?? null,
        review_mode: null,
        reason: 'new payee',
        suggestions: server.suggestions,
      }))
      .slice(start, start + 2),
    next_cursor: next,
  })
}

async function undecided(request: Request, path: string): Promise<Response> {
  if (!server.loggedIn) return error(401, 'login_required', 'Log in to continue.')
  if (path === '/api/v1/undecided/move') {
    const body = (await request.json()) as { actual_category: string; category_id: number }
    server.decided.push(body)
    server.undecided = server.undecided.filter((g) => g.actual_category !== body.actual_category)
    return Response.json({ moved: 1 })
  }
  return Response.json({
    groups: server.undecided.map((group) => ({
      actual_category: group.actual_category,
      rows: group.ids.length,
      total_minor: server.transactions
        .filter((t) => group.ids.includes(t.id))
        .reduce((sum, t) => sum + t.amount_minor, 0),
    })),
  })
}

async function transactions(request: Request, path: string): Promise<Response> {
  if (!server.loggedIn) return error(401, 'login_required', 'Log in to continue.')
  const category = /^\/api\/v1\/transactions\/(\d+)\/category$/.exec(path)
  if (category !== null) {
    const id = Number(category[1])
    const { category_id } = (await request.json()) as { category_id: number }
    const found = server.transactions.find((t) => t.id === id)
    if (found === undefined) return error(404, 'not_found', 'There are no such undecided rows.')
    server.decided.push({ id, category_id })
    if (server.brings) server.ruleSuggestions.push(server.brings)
    server.brings = undefined
    server.reviewing = server.reviewing.filter((other) => other !== id)
    Object.assign(found, {
      category_id,
      category: 'Groceries',
      undecided: false,
      categorization_reason: 'Set by Sam',
    })
    server.undecided = server.undecided.map((g) => ({
      ...g,
      ids: g.ids.filter((other) => other !== id),
    }))
    server.undecided = server.undecided.filter((g) => g.ids.length > 0)
    return Response.json(found)
  }
  const transfer = /^\/api\/v1\/transactions\/(\d+)\/transfer$/.exec(path)
  if (transfer !== null) {
    const id = Number(transfer[1])
    const { account_id } = (await request.json()) as { account_id: number }
    server.decided.push({ id, account_id })
    server.reviewing = server.reviewing.filter((other) => other !== id)
    return Response.json({
      ...server.transactions.find((t) => t.id === id),
      transfer_account: server.accounts.find((a) => a.id === account_id)?.name,
      transfer_account_id: account_id,
    })
  }
  const splits = /^\/api\/v1\/transactions\/(\d+)\/splits$/.exec(path)
  if (splits !== null) {
    const id = Number(splits[1])
    const { lines } = (await request.json()) as { lines: unknown[] }
    server.reviewing = server.reviewing.filter((other) => other !== id)
    return Response.json({
      ...server.transactions.find((t) => t.id === id),
      split: true,
      split_categories: lines.length,
    })
  }
  if (path === '/api/v1/transactions') {
    // The cursor is the index to start at. Of the filters, only the search (in the payee and
    // raw description) and the account narrow the list here; the rest are just recorded.
    const { after, ...filters } = Object.fromEntries(new URL(request.url).searchParams)
    server.listedWith = filters
    const q = filters.q?.toLowerCase()
    const picked = server.transactions.filter(
      (t) =>
        (q === undefined || `${t.payee ?? ''} ${t.raw_description}`.toLowerCase().includes(q)) &&
        (filters.account === undefined || String(t.account_id) === filters.account) &&
        (filters.actual_category === undefined ||
          server.undecided.some(
            (g) => g.actual_category === filters.actual_category && g.ids.includes(t.id),
          )),
    )
    const start = Number(after ?? '0')
    const page = picked.slice(start, start + 2)
    const next = start + 2 < picked.length ? String(start + 2) : null
    return Response.json({
      transactions: page.map((t) => ({
        id: t.id,
        date: t.date,
        amount_minor: t.amount_minor,
        status: t.status,
        payee: t.payee,
        raw_description: t.raw_description,
        account_id: t.account_id,
        account: t.account,
        category_id: t.category_id,
        category: t.category,
        split: t.split,
        split_categories: t.split_categories,
        transfer_account: t.transfer_account,
        tags: t.tags,
      })),
      next_cursor: next,
    })
  }
  const found = server.transactions.find((t) => `/api/v1/transactions/${String(t.id)}` === path)
  if (found !== undefined && request.method === 'DELETE') {
    server.transactions = server.transactions.filter((t) => t !== found)
    return new Response(null, { status: 204 })
  }
  const changing = server.transactions.find((t) => `/api/v1/transactions/${String(t.id)}` === path)
  if (changing !== undefined && request.method === 'PATCH') {
    const change = (await request.json()) as Record<string, unknown>
    if (Array.isArray(change.tags) && change.tags.includes('no!')) {
      return invalid({ tags: 'Use letters, digits, - and _ in a tag.' })
    }
    server.edits.push({ id: changing.id, ...change })
    // BAKERY stands for a name that finds the payee the row has already, so it stays as it was.
    Object.assign(changing, change, change.payee === 'BAKERY' && { payee: changing.payee })
    return Response.json(changing)
  }
  const excluding = server.transactions.find(
    (t) => `/api/v1/transactions/${String(t.id)}/excluded` === path,
  )
  if (excluding !== undefined && request.method === 'PUT') {
    const { excluded } = (await request.json()) as { excluded: boolean }
    excluding.excluded = excluded
    return Response.json(excluding)
  }
  return found ? Response.json(found) : error(404, 'not_found', "There's no such transaction.")
}

async function session(request: Request): Promise<Response> {
  if (request.method === 'GET') {
    if (!server.loggedIn) return error(401, 'login_required', 'Log in to continue.')
    return Response.json({ username: 'sam', display_name: 'Sam' })
  }
  if (request.method === 'DELETE') {
    server.loggedIn = false
    return new Response(null, { status: 204 })
  }
  if (server.failures >= 5) {
    return error(429, 'too_many_attempts', 'Too many attempts. Try again in 15 minutes.')
  }
  const { username, password } = (await request.json()) as Record<string, string>
  if (username?.trim().toLowerCase() !== 'sam' || password !== server.password) {
    server.failures += 1
    return error(401, 'login_failed', 'Wrong username or password.')
  }
  server.failures = 0
  server.loggedIn = true
  return new Response(null, { status: 204 })
}

function invalid(fields: Record<string, string>) {
  return Response.json(
    { error: { code: 'validation_failed', message: 'Some details need another look.', fields } },
    { status: 422 },
  )
}

function passwordProblems(password = '', again = ''): Record<string, string> {
  if (password.length < 12) return { password: 'Use at least 12 characters.' }
  if (password !== again) return { password_again: "The passwords don't match." }
  return {}
}

async function profile(request: Request, path: string): Promise<Response> {
  if (!server.loggedIn) return error(401, 'login_required', 'Log in to continue.')
  if (path === '/api/v1/profile/password') {
    const body = (await request.json()) as Record<string, string>
    if (body.current_password !== server.password) {
      return invalid({ current_password: "That isn't your current password." })
    }
    const problems = passwordProblems(body.password, body.password_again)
    if (Object.keys(problems).length > 0) return invalid(problems)
    server.password = body.password ?? ''
    return new Response(null, { status: 204 })
  }
  if (path === '/api/v1/profile/palette') {
    const body = (await request.json()) as { palette: string | null }
    if (body.palette !== null && !/^[a-z0-9-]{1,32}$/.test(body.palette)) {
      return invalid({ palette: 'Choose a palette from the list.' })
    }
    server.palette = body.palette
  } else if (request.method === 'PUT') {
    const body = (await request.json()) as {
      display_locale: string | null
      week_start: number | null
    }
    if (body.display_locale === 'de-AT') {
      return invalid({ display_locale: 'Choose a locale from the list.' })
    }
    server.locale = body.display_locale
    server.weekStart = body.week_start
  }
  return Response.json({
    username: server.username,
    display_name: 'Sam',
    display_locale: server.locale,
    week_start: server.weekStart,
    palette: server.palette,
  })
}

const dead = () =>
  error(
    410,
    'reset_link_dead',
    'This reset link has expired or was already used. Ask for a new one.',
  )

async function reset(request: Request, path: string): Promise<Response> {
  const body = (await request.json()) as Record<string, string>
  if (server.resetToken === undefined || body.token !== server.resetToken) return dead()
  if (path === '/api/v1/password-reset/check') return new Response(null, { status: 204 })
  const problems = passwordProblems(body.password, body.password_again)
  if (Object.keys(problems).length > 0) return invalid(problems)
  server.password = body.password ?? ''
  server.resetToken = undefined
  server.loggedIn = true
  return new Response(null, { status: 204 })
}

async function categories(request: Request, path: string): Promise<Response> {
  if (path === '/api/v1/categories/starter') {
    server.groups = [
      {
        id: 1,
        name: 'Food',
        kind: 'expense',
        hidden: false,
        categories: [{ id: 11, name: 'Groceries', hidden: false }],
      },
      { id: 2, name: 'Pets', kind: 'expense', hidden: true, categories: [] },
    ]
    return new Response(null, { status: 204 })
  }
  if (path === '/api/v1/category-groups' && request.method === 'POST') {
    const { name, kind } = (await request.json()) as { name: string; kind: string }
    if (server.groups.some((group) => group.name === name)) {
      return invalid({ name: `There's already a group called ${name}.` })
    }
    server.groups.push({ id: 3, name, kind, hidden: false, categories: [] })
    return Response.json({ id: 3 }, { status: 201 })
  }
  return Response.json({ groups: server.groups })
}

function serverUp() {
  vi.stubGlobal(
    'fetch',
    vi.fn((request: Request) => answer(request)),
  )
}

function serverDown() {
  vi.stubGlobal(
    'fetch',
    vi.fn(() => Promise.reject(new TypeError('Failed to fetch'))),
  )
}

// jsdom has no layout, so no scrolling; the picker scrolls its highlighted option into view.
Element.prototype.scrollIntoView = () => undefined

/** The OS's light or dark, which jsdom doesn't have: what `matchMedia` answers, and who listens. */
const os = { dark: false, listeners: new Set<() => void>() }
globalThis.matchMedia = (query: string) =>
  ({
    matches: query === '(prefers-color-scheme: dark)' && os.dark,
    addEventListener: (_type: string, listener: () => void) => os.listeners.add(listener),
  }) as unknown as MediaQueryList

beforeEach(() => {
  server = {
    setupDone: true,
    loggedIn: true,
    failures: 0,
    code: SETUP_CODE,
    password: PASSWORD,
    locale: null,
    weekStart: null,
    palette: null,
    username: 'sam',
    groups: [],
    accounts: [],
    transactions: [],
    undecided: [],
    reviewing: [],
    payees: [],
    slips: [],
    suggestions: [],
    ruleSuggestions: [],
    accepted: [],
    decided: [],
    edits: [],
    batches: [],
    edited: 0,
    undone: [],
    bank: {
      keySet: true,
      connection: null,
      claimed: [],
      disconnected: 0,
      synced: 0,
      reconnected: 0,
    },
  }
  serverUp()
  os.dark = false
  localStorage.clear()
})

/** An account, with `fields` in place of the usual ones. */
const fakeAccount = (id: number, fields: Partial<Account>): Account => ({
  id,
  name: `Account ${String(id)}`,
  institution: null,
  type: 'checking',
  role: 'budgeted',
  closed: false,
  in_net_worth: true,
  balances_only: false,
  connection_id: null,
  balance_entry: 'manual',
  sync: null,
  balance_minor: 0,
  app_balance_minor: 0,
  opening_balance_minor: 0,
  opening_date: '2025-12-31',
  rows: 0,
  last_transaction_date: null,
  drift: { sign_corrected: false, bank_comparison: null, flag: null, adjustments: [] },
  ...fields,
})

// Every test's app is unmounted after it, so a leftover one can't fetch from the next test's
// fake server.
enableAutoUnmount(afterEach)

afterEach(() => {
  vi.unstubAllEnvs()
  vi.unstubAllGlobals()
  vi.useRealTimers()
})

async function open(path: string) {
  const router = createAppRouter(createMemoryHistory())
  await router.push(path)
  const queryClient = new QueryClient()
  const wrapper = mount(App, { global: { plugins: [router, [VueQueryPlugin, { queryClient }]] } })
  await flushPromises()
  return { queryClient, router, wrapper }
}

function links(wrapper: Awaited<ReturnType<typeof open>>['wrapper'], nav: string) {
  return wrapper.get(`nav[aria-label="${nav}"]`).findAll('a')
}

describe('the app shell', () => {
  it('lands on Transactions', async () => {
    const { router, wrapper } = await open('/')
    expect(router.currentRoute.value.path).toBe('/transactions')
    expect(wrapper.get('h1').text()).toBe('Transactions')
  })

  it('has its tabs on phones', async () => {
    const { wrapper } = await open('/')
    expect(links(wrapper, 'Tabs').map((a) => a.text())).toEqual([
      'Transactions',
      'Review',
      'Budget',
      'Accounts',
      'More',
    ])
  })

  it('lists every screen in the desktop sidebar', async () => {
    const { wrapper } = await open('/')
    expect(links(wrapper, 'Sidebar').map((a) => a.text())).toEqual([
      'Transactions',
      'Review',
      'Budget',
      'Accounts',
      'Spending',
      'Cash flow',
      'Transfers',
      'Categories',
      'Import from Actual',
      'Import a file',
      'Re-check history',
      'Categorizer accuracy',
      'Settings',
    ])
  })

  it('counts what waits in Review on its tab, past 99 for a screen reader only', async () => {
    server.reviewing = Array.from({ length: 120 }, (_, id) => id + 1)
    const { wrapper } = await open('/')
    for (const nav of ['Tabs', 'Sidebar']) {
      const review = links(wrapper, nav).find((a) => a.text().includes('Review'))
      expect(review?.text(), nav).toContain('99+')
      expect(review?.text(), nav).toContain('120 waiting')
    }
  })

  it('lists the rest under More', async () => {
    const { wrapper } = await open('/more')
    expect(wrapper.get('h1').text()).toBe('More')
    expect(
      wrapper
        .get('main')
        .findAll('a')
        .map((a) => a.text()),
    ).toEqual([
      'Spending',
      'Cash flow',
      'Transfers',
      'Categories',
      'Import from Actual',
      'Import a file',
      'Re-check history',
      'Categorizer accuracy',
      'Settings',
    ])
  })

  it('marks More as the current tab on the screens it lists', async () => {
    const { wrapper } = await open('/categories')
    expect(wrapper.get('h1').text()).toBe('Categories')
    const current = links(wrapper, 'Tabs').filter((a) => a.attributes('aria-current') === 'page')
    expect(current.map((a) => a.text())).toEqual(['More'])
  })

  it('moves between screens from the tabs', async () => {
    const { router, wrapper } = await open('/transactions')
    const accounts = links(wrapper, 'Tabs').find((a) => a.text() === 'Accounts')
    await accounts?.trigger('click')
    await flushPromises()
    expect(router.currentRoute.value.path).toBe('/accounts')
    expect(wrapper.get('h1').text()).toBe('Accounts')
  })

  it('offers the first steps while Transactions is empty', async () => {
    const { router, wrapper } = await open('/transactions')
    const links = wrapper.get('main').findAll('a')
    expect(links.map((a) => [a.text(), a.attributes('href')])).toEqual([
      ['Import from Actual', '/import'],
      ['Set up categories', '/categories'],
    ])
    await links[1]?.trigger('click')
    await flushPromises()
    expect(router.currentRoute.value.path).toBe('/categories')
  })

  it("doesn't show the wizard once setup is done", async () => {
    const { router, wrapper } = await open('/setup')
    expect(router.currentRoute.value.path).toBe('/transactions')
    expect(wrapper.get('h1').text()).toBe('Transactions')
  })

  it('says so for an address that is no screen', async () => {
    const { wrapper } = await open('/transactions/whatever')
    expect(wrapper.get('h1').text()).toBe('Not found')
  })
})

describe('before setup', () => {
  it('shows only the wizard, whatever the address', async () => {
    server.setupDone = false
    const { router, wrapper } = await open('/accounts')
    expect(router.currentRoute.value.path).toBe('/setup')
    expect(wrapper.get('h1').text()).toBe('Set up Saltcellar')
    expect(wrapper.find('nav').exists()).toBe(false)
  })
})

type Wrapper = Awaited<ReturnType<typeof open>>['wrapper']

async function submit(wrapper: Wrapper, values: Record<string, string>) {
  for (const [name, value] of Object.entries(values)) {
    await wrapper.get(`[name="${name}"]`).setValue(value)
  }
  await wrapper.get('form').trigger('submit')
  await flushPromises()
}

/** Opens the searchable list on `field`, types `query` and taps the option reading `option`. */
async function choose(wrapper: Wrapper, field: string, query: string, option: string) {
  const input = wrapper.get(`#${field}`)
  await input.trigger('click')
  await input.setValue(query)
  await flushPromises()
  const match = wrapper.findAll('[role="option"]').find((o) => o.text() === option)
  if (match === undefined) throw new Error(`no option ${option} for ${query} in ${field}`)
  await match.trigger('click')
  await flushPromises()
}

/** The options the list on `field` shows once tapped, after typing `query`. */
async function optionsFor(wrapper: Wrapper, field: string, query?: string) {
  const input = wrapper.get(`#${field}`)
  await input.trigger('click')
  if (query !== undefined) await input.setValue(query)
  await flushPromises()
  return wrapper.findAll('[role="option"]').map((o) => o.text())
}

async function chooseHousehold(wrapper: Wrapper) {
  await choose(wrapper, 'currency', 'euro', 'Euro (EUR)')
  await choose(wrapper, 'timezone', 'berlin', 'Europe/Berlin')
  await wrapper.get('form').trigger('submit')
  await flushPromises()
}

describe('the setup wizard', () => {
  beforeEach(() => {
    server.setupDone = false
  })

  it('refuses a wrong code and says where to find the right one', async () => {
    const { wrapper } = await open('/setup')
    await submit(wrapper, { code: 'WXYZ-WXYZ' })
    expect(wrapper.get('form').text()).toContain("That isn't the setup code.")
    expect(wrapper.find('[name="code"]').exists()).toBe(true)
  })

  it('asks for the currency and timezone once the code is right', async () => {
    const { wrapper } = await open('/setup')
    await submit(wrapper, { code: SETUP_CODE })
    expect(wrapper.find('[name="code"]').exists()).toBe(false)
    expect(wrapper.find('[name="currency"]').exists()).toBe(true)
    expect(wrapper.find('[name="timezone"]').exists()).toBe(true)
  })

  it("suggests the browser locale's currency and the browser's timezone", async () => {
    vi.stubEnv('TZ', 'Asia/Tokyo')
    const { wrapper } = await open('/setup')
    await submit(wrapper, { code: SETUP_CODE })
    expect(wrapper.get<HTMLInputElement>('#currency').element.value).toBe('US Dollar (USD)')
    expect(wrapper.get<HTMLInputElement>('#timezone').element.value).toBe('Asia/Tokyo')
  })

  it('lists every currency the server offers when the field is tapped, even with one chosen', async () => {
    const { wrapper } = await open('/setup')
    await submit(wrapper, { code: SETUP_CODE })
    expect(await optionsFor(wrapper, 'currency')).toEqual([
      'Euro (EUR)',
      'Japanese Yen (JPY)',
      'US Dollar (USD)',
    ])
  })

  it('finds currencies by name or code', async () => {
    const { wrapper } = await open('/setup')
    await submit(wrapper, { code: SETUP_CODE })
    expect(await optionsFor(wrapper, 'currency', 'yen')).toEqual(['Japanese Yen (JPY)'])
    expect(await optionsFor(wrapper, 'currency', 'eur')).toEqual(['Euro (EUR)'])
  })

  it('asks for the first login after the currency and timezone', async () => {
    const { wrapper } = await open('/setup')
    await submit(wrapper, { code: SETUP_CODE })
    await chooseHousehold(wrapper)
    for (const name of ['display_name', 'username', 'password', 'password_again']) {
      expect(wrapper.find(`[name="${name}"]`).exists(), name).toBe(true)
    }
    expect(wrapper.get<HTMLInputElement>('[name="password"]').element.type).toBe('password')
    expect(wrapper.get<HTMLInputElement>('[name="password_again"]').element.type).toBe('password')
  })

  it('finishes setup in one go and lands on Transactions', async () => {
    const { router, wrapper } = await open('/setup')
    await submit(wrapper, { code: SETUP_CODE })
    await chooseHousehold(wrapper)
    await submit(wrapper, {
      display_name: 'Sam',
      username: 'sam',
      password: 'correct horse battery',
      password_again: 'correct horse battery',
    })
    expect(server.finishedWith).toEqual({
      code: SETUP_CODE,
      currency: 'EUR',
      timezone: 'Europe/Berlin',
      display_name: 'Sam',
      username: 'sam',
      password: 'correct horse battery',
      password_again: 'correct horse battery',
    })
    expect(router.currentRoute.value.path).toBe('/transactions')
    expect(wrapper.get('h1').text()).toBe('Transactions')
    expect(wrapper.find('nav[aria-label="Tabs"]').exists()).toBe(true)
  })

  async function toLogin() {
    const opened = await open('/setup')
    await submit(opened.wrapper, { code: SETUP_CODE })
    await chooseHousehold(opened.wrapper)
    return opened
  }

  const login = { display_name: 'Sam', username: 'sam' }

  it('refuses an 11-character password with an error on the field', async () => {
    const { router, wrapper } = await toLogin()
    await submit(wrapper, { ...login, password: 'elevenchars', password_again: 'elevenchars' })
    expect(router.currentRoute.value.path).toBe('/setup')
    expect(wrapper.get('#password-error').text()).toBe('Use at least 12 characters.')
    expect(wrapper.get('[name="password"]').attributes('aria-describedby')).toContain(
      'password-error',
    )
    expect(wrapper.get('[name="password"]').attributes('aria-invalid')).toBe('true')
  })

  it('refuses mismatched passwords with an error on the second', async () => {
    const { wrapper } = await toLogin()
    await submit(wrapper, {
      ...login,
      password: 'correct horse battery',
      password_again: 'correct horse batter',
    })
    expect(wrapper.get('#password_again-error').text()).toBe("The passwords don't match.")
    expect(wrapper.find('#password-error').exists()).toBe(false)
  })

  it('goes back to the currency when the server refuses it', async () => {
    server.refuse = { currency: 'Choose a currency from the list.' }
    const { wrapper } = await toLogin()
    await submit(wrapper, {
      ...login,
      password: 'correct horse battery',
      password_again: 'correct horse battery',
    })
    expect(wrapper.get('#currency-error').text()).toBe('Choose a currency from the list.')
  })

  it("keeps the login's errors after a trip back to the currency", async () => {
    server.refuse = { currency: 'Choose a currency from the list.' }
    const { wrapper } = await toLogin()
    await submit(wrapper, { ...login, password: 'elevenchars', password_again: 'elevenchars' })
    expect(wrapper.find('#currency-error').exists()).toBe(true)
    await wrapper.get('form').trigger('submit')
    await flushPromises()
    expect(wrapper.find('#currency-error').exists()).toBe(false)
    expect(wrapper.get('#password-error').text()).toBe('Use at least 12 characters.')
  })

  it('asks for the code again if the app restarted with a new one', async () => {
    const { wrapper } = await toLogin()
    server.code = 'JKLM-NPQR'
    await submit(wrapper, {
      ...login,
      password: 'correct horse battery',
      password_again: 'correct horse battery',
    })
    expect(wrapper.get('#code-error').text()).toContain("That isn't the setup code.")
  })

  it("says so if the server can't be reached at the end", async () => {
    const { router, wrapper } = await toLogin()
    serverDown()
    await submit(wrapper, {
      ...login,
      password: 'correct horse battery',
      password_again: 'correct horse battery',
    })
    expect(router.currentRoute.value.path).toBe('/setup')
    expect(wrapper.get('form [role="alert"]').text()).toBe("Can't reach the server.")
  })

  it('finds IANA timezones by any part of their name', async () => {
    const { wrapper } = await open('/setup')
    await submit(wrapper, { code: SETUP_CODE })
    expect(await optionsFor(wrapper, 'timezone', 'chicago')).toEqual(['America/Chicago'])
  })
})

describe('before setup, with the server briefly unreachable', () => {
  it('still sends every address to the wizard once the server answers', async () => {
    server.setupDone = false
    serverDown()
    const { router } = await open('/accounts')
    serverUp()
    await router.push('/settings')
    expect(router.currentRoute.value.path).toBe('/setup')
  })
})

describe('the server banner', () => {
  it("isn't there while the server answers", async () => {
    const { wrapper } = await open('/')
    expect(wrapper.find('[role="alert"]').exists()).toBe(false)
  })

  it('says so when the server is unreachable', async () => {
    serverDown()
    const { wrapper } = await open('/')
    expect(wrapper.get('[role="alert"]').text()).toContain("Can't reach the server")
  })

  it('goes away once the server answers again', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval'] })
    serverDown()
    const { wrapper } = await open('/')
    expect(wrapper.find('[role="alert"]').exists()).toBe(true)
    serverUp()
    await vi.advanceTimersByTimeAsync(5_000)
    await flushPromises()
    expect(wrapper.find('[role="alert"]').exists()).toBe(false)
  })
})

describe('logging in', () => {
  beforeEach(() => {
    server.loggedIn = false
  })

  it('sends a logged-out visit to the log-in page, and back there afterwards', async () => {
    const { router, wrapper } = await open('/accounts')
    expect(router.currentRoute.value.path).toBe('/login')
    expect(router.currentRoute.value.query).toEqual({ next: '/accounts' })
    expect(wrapper.get('h1').text()).toBe('Log in')
    expect(wrapper.find('nav').exists()).toBe(false)
    expect(wrapper.get<HTMLInputElement>('[name="password"]').element.type).toBe('password')

    await submit(wrapper, { username: 'Sam', password: PASSWORD })
    expect(server.loggedIn).toBe(true)
    expect(router.currentRoute.value.path).toBe('/accounts')
    expect(wrapper.get('h1').text()).toBe('Accounts')
  })

  it('says the details are wrong, but not which', async () => {
    const { router, wrapper } = await open('/accounts')
    await submit(wrapper, { username: 'sam', password: 'correct horse batter' })
    expect(router.currentRoute.value.path).toBe('/login')
    expect(wrapper.get('form [role="alert"]').text()).toBe('Wrong username or password.')
    expect(wrapper.get<HTMLInputElement>('[name="password"]').element.value).toBe('')
  })

  it('says how long to wait once the throttle pauses the username', async () => {
    server.failures = 5
    const { router, wrapper } = await open('/login')
    await submit(wrapper, { username: 'sam', password: PASSWORD })
    expect(router.currentRoute.value.path).toBe('/login')
    expect(wrapper.get('form [role="alert"]').text()).toBe(
      'Too many attempts. Try again in 15 minutes.',
    )
  })

  it('lands on Transactions when there was nowhere before, or somewhere outside the app', async () => {
    for (const path of [
      '/login',
      '/login?next=//elsewhere.example.test/x',
      '/login?next=https://elsewhere.example.test',
    ]) {
      server.loggedIn = false
      const { router, wrapper } = await open(path)
      await submit(wrapper, { username: 'sam', password: PASSWORD })
      expect(router.currentRoute.value.path, path).toBe('/transactions')
    }
  })

  it('sends the app to log in when a call finds the session gone, and back afterwards', async () => {
    server.loggedIn = true
    const { router, wrapper } = await open('/categories')
    server.loggedIn = false
    await call(client.GET('/api/v1/household')).catch(() => undefined)
    await flushPromises()
    expect(router.currentRoute.value.path).toBe('/login')
    expect(router.currentRoute.value.query).toEqual({ next: '/categories' })

    await submit(wrapper, { username: 'sam', password: PASSWORD })
    expect(router.currentRoute.value.path).toBe('/categories')
  })

  it("shows the screen anyway, under the banner, if the server can't be asked", async () => {
    serverDown()
    const { router, wrapper } = await open('/accounts')
    expect(router.currentRoute.value.path).toBe('/accounts')
    expect(wrapper.get('[role="alert"]').text()).toContain("Can't reach the server")
  })
  it('shows the screen anyway if the server goes away between the two questions', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn((request: Request) =>
        [
          '/api/v1/session',
          '/api/v1/profile',
          '/api/v1/bank-connection',
          '/api/v1/accounts',
          '/api/v1/household',
        ].includes(new URL(request.url).pathname)
          ? Promise.reject(new TypeError('Failed to fetch'))
          : answer(request),
      ),
    )
    // A screen that asks the server nothing itself, beyond the shell's profile (for the palette),
    // bank connection (for the paused banner) and the sync status's accounts and household, which
    // are gone too: one that asked more would
    // find the login gone.
    const { router } = await open('/more')
    expect(router.currentRoute.value.path).toBe('/more')
  })
})

describe('logging out', () => {
  it('is under More, and ends on the log-in page', async () => {
    const { router, wrapper } = await open('/more')
    const button = wrapper
      .get('main')
      .findAll('button')
      .find((b) => b.text() === 'Log out')
    await button?.trigger('click')
    await flushPromises()
    expect(server.loggedIn).toBe(false)
    expect(router.currentRoute.value.path).toBe('/login')
    expect(router.currentRoute.value.query).toEqual({})
  })

  it('is at the foot of the desktop sidebar too', async () => {
    const { router, wrapper } = await open('/transactions')
    await wrapper.get('nav[aria-label="Sidebar"] button').trigger('click')
    await flushPromises()
    expect(server.loggedIn).toBe(false)
    expect(router.currentRoute.value.path).toBe('/login')
  })

  it('asks for a login again on the next visit', async () => {
    const { router, wrapper } = await open('/more')
    await wrapper.get('main button').trigger('click')
    await flushPromises()
    await router.push('/accounts')
    expect(router.currentRoute.value.path).toBe('/login')
    expect(router.currentRoute.value.query).toEqual({ next: '/accounts' })
  })
})

describe('Settings', () => {
  it('lists Profile, Categories, Budgets, Rules & payees, Bank connection & sync and Imports, and opens Profile', async () => {
    const { router, wrapper } = await open('/settings')
    const links = wrapper.get('main').findAll('a')
    expect(links.map((a) => [a.text(), a.attributes('href')])).toEqual([
      ['Profile', '/settings/profile'],
      ['Categories', '/categories'],
      ['Budgets', '/settings/budgets'],
      ['Rules & payees', '/settings/rules'],
      ['Bank connection & sync', '/settings/bank'],
      ['Imports', '/settings/imports'],
    ])
    await links[0]?.trigger('click')
    await flushPromises()
    expect(router.currentRoute.value.path).toBe('/settings/profile')
    expect(wrapper.get('h1').text()).toBe('Profile')
  })
})

describe('Settings › Bank connection & sync', () => {
  const buttons = (wrapper: Wrapper) =>
    wrapper
      .get('main')
      .findAll('button')
      .map((b) => b.text())
  const press = async (wrapper: Wrapper, label: string, nth = 0) => {
    await wrapper
      .get('main')
      .findAll('button')
      .filter((b) => b.text() === label)
      [nth]?.trigger('click')
    await flushPromises()
  }
  const paste = async (wrapper: Wrapper, token: string) => {
    await wrapper.get('input[name="setup_token"]').setValue(token)
    await wrapper.get('form').trigger('submit')
    await flushPromises()
  }

  it('says there is no secret key, and offers no way to claim', async () => {
    server.bank.keySet = false
    const { wrapper } = await open('/settings/bank')
    expect(wrapper.get('h1').text()).toBe('Bank connection & sync')
    expect(wrapper.get('[data-testid="key-missing"]').text()).toContain('BUDGET_SECRET_KEY')
    expect(wrapper.find('form').exists()).toBe(false)
    expect(server.bank.claimed).toEqual([])
  })

  it('claims a pasted token and shows connected', async () => {
    const { wrapper } = await open('/settings/bank')
    expect(wrapper.find('[data-testid="connection-state"]').exists()).toBe(false)
    await paste(wrapper, 'c2V0dXA=')
    expect(server.bank.claimed).toEqual(['c2V0dXA='])
    expect(wrapper.get('[data-testid="connection-state"]').text()).toBe(
      'SimpleFIN Bridge · connected',
    )
    expect(wrapper.find('input[name="setup_token"]').exists()).toBe(false)
    expect(buttons(wrapper)).toEqual([
      'Sync now',
      'Replace setup token…',
      'Disconnect',
      'Save time',
    ])
  })

  it('syncs now and says what the sync did', async () => {
    server.bank.connection = {
      label: 'SimpleFIN Bridge',
      status: 'ok',
      paused: false,
      last_sync: null,
      banks: [],
    }
    const { wrapper } = await open('/settings/bank')
    expect(wrapper.find('[data-testid="last-sync"]').exists()).toBe(false)
    await press(wrapper, 'Sync now')
    expect(server.bank.synced).toBe(1)
    expect(wrapper.get('[data-testid="last-sync"]').text()).toBe('Last sync: 2 rows added')
  })

  it('names what is wrong with a token', async () => {
    const { wrapper } = await open('/settings/bank')
    await paste(wrapper, 'nonsense')
    expect(wrapper.get('#setup_token-error').text()).toBe("That doesn't look like a setup token.")
    await paste(wrapper, 'used')
    expect(wrapper.get('[role="alert"]').text()).toBe("SimpleFIN didn't accept that token.")
    expect(wrapper.find('[data-testid="connection-state"]').exists()).toBe(false)
  })

  it('replaces the token from a form that Cancel closes', async () => {
    server.bank.connection = {
      label: 'SimpleFIN Bridge',
      status: 'ok',
      paused: false,
      last_sync: null,
      banks: [],
    }
    const { wrapper } = await open('/settings/bank')
    await press(wrapper, 'Replace setup token…')
    expect(wrapper.find('input[name="setup_token"]').exists()).toBe(true)
    await press(wrapper, 'Cancel')
    expect(wrapper.find('input[name="setup_token"]').exists()).toBe(false)

    await press(wrapper, 'Replace setup token…')
    await paste(wrapper, 'bmV3')
    expect(server.bank.claimed).toEqual(['bmV3'])
    expect(wrapper.find('input[name="setup_token"]').exists()).toBe(false)
  })

  it.each([
    [
      'token_revoked',
      'Bank sync stopped. Get a new setup token from SimpleFIN and paste it in Settings.',
    ],
    [
      'unpaid',
      'SimpleFIN subscription unpaid. Bank sync stopped. Pay it, then paste a new setup token in Settings.',
    ],
    [
      'key_mismatch',
      'Bank sync stopped. The secret key changed. Paste a new setup token in Settings.',
    ],
  ])('shows the paused banner on every screen (%s)', async (status, text) => {
    server.bank.connection = {
      label: 'SimpleFIN Bridge',
      status,
      paused: true,
      last_sync: null,
      banks: [],
    }
    for (const path of ['/transactions', '/accounts', '/settings', '/settings/bank']) {
      const { wrapper } = await open(path)
      expect(wrapper.get('[data-testid="paused-banner"]').text(), path).toBe(text)
      expect(wrapper.get('[data-testid="paused-banner"] a').attributes('href')).toBe(
        '/settings/bank',
      )
    }
  })

  it('shows no banner while the connection works, or without one', async () => {
    server.bank.connection = {
      label: 'SimpleFIN Bridge',
      status: 'ok',
      paused: false,
      last_sync: null,
      banks: [],
    }
    expect((await open('/accounts')).wrapper.find('[data-testid="paused-banner"]').exists()).toBe(
      false,
    )
    server.bank.connection = null
    expect((await open('/accounts')).wrapper.find('[data-testid="paused-banner"]').exists()).toBe(
      false,
    )
  })

  it('shows a paused connection with the way out', async () => {
    server.bank.connection = {
      label: 'SimpleFIN Bridge',
      status: 'key_mismatch',
      paused: true,
      last_sync: null,
      banks: [],
    }
    const { wrapper } = await open('/settings/bank')
    expect(wrapper.get('[data-testid="connection-state"]').text()).toBe(
      'SimpleFIN Bridge · Sync paused',
    )
    expect(wrapper.get('main').text()).toContain('The secret key changed. Paste a new setup token.')
    expect(wrapper.find('form').exists()).toBe(true)
  })

  const bankRow = (fields: Record<string, unknown>) => ({
    name: 'Demo Credit Union',
    accounts: 2,
    state: 'ok',
    message: null,
    days: null,
    last_refreshed_at: '2026-10-21T09:00:00Z',
    fix: false,
    ...fields,
  })

  it('lists each bank link with its state and the way to fix one that needs it', async () => {
    server.bank.connection = {
      label: 'SimpleFIN Bridge',
      status: 'ok',
      paused: false,
      last_sync: null,
      banks: [
        bankRow({ name: 'First Demo Bank', accounts: 1 }),
        bankRow({
          state: 'needs_reconnecting',
          message: 'Demo Credit Union needs you to sign in again.',
          fix: true,
        }),
        bankRow({
          name: 'Demo Savings Bank',
          state: 'stale',
          message: "Bank hasn't updated in 4 days.",
        }),
        bankRow({ name: 'Demo Brokerage', accounts: 1, state: 'balances_only' }),
      ],
    }
    const { wrapper } = await open('/settings/bank')
    const rows = wrapper.findAll('[data-testid="bank"]')
    expect(rows.map((row) => row.get('[data-state]').text())).toEqual([
      'OK',
      'Needs reconnecting',
      'Stale',
      'Balances only',
    ])
    const needs = rows[1]
    expect(needs?.text()).toContain('2 accounts')
    expect(needs?.text()).toContain('Demo Credit Union needs you to sign in again.')
    expect(needs?.text()).toContain('Last refreshed Oct 21, 2026')
    expect(rows[2]?.text()).toContain("Bank hasn't updated in 4 days.")
    // Only the bank that needs it has the fix.
    expect(wrapper.findAll('a[href^="https://"]').map((a) => a.text())).toEqual([
      'Fix at SimpleFIN ↗',
    ])
    const fix = wrapper.get('a[href^="https://"]')
    expect(fix.attributes('target')).toBe('_blank')
    expect(fix.attributes('rel')).toContain('noopener')

    await press(wrapper, 'Done, sync now')
    expect(server.bank.reconnected).toBe(1)
    expect(server.bank.synced).toBe(0)
  })

  it('asks before disconnecting, and then the accounts are left alone', async () => {
    server.bank.connection = {
      label: 'SimpleFIN Bridge',
      status: 'ok',
      paused: false,
      last_sync: null,
      banks: [],
    }
    const { wrapper } = await open('/settings/bank')
    await press(wrapper, 'Disconnect')
    expect(wrapper.get('[role="alert"]').text()).toContain('accounts and transactions stay')
    expect(server.bank.disconnected).toBe(0)
    await press(wrapper, 'Cancel')
    expect(buttons(wrapper)).toEqual([
      'Sync now',
      'Replace setup token…',
      'Disconnect',
      'Save time',
    ])

    await press(wrapper, 'Disconnect')
    // The confirming Disconnect.
    await press(wrapper, 'Disconnect')
    expect(server.bank.disconnected).toBe(1)
    expect(wrapper.find('[data-testid="connection-state"]').exists()).toBe(false)
    expect(wrapper.find('form').exists()).toBe(true)
  })
})

describe('Settings › Imports', () => {
  const batch = (id: number, state: string): ImportBatch => ({
    id,
    imported_at: '2026-10-30T02:30:00.000Z',
    format: 'actual',
    file_name: 'export.zip',
    imported_by: 'Sam',
    added: 80,
    matched: 0,
    state,
  })
  const buttons = (wrapper: Wrapper) =>
    wrapper
      .get('main')
      .findAll('button')
      .map((b) => b.text())

  it('says so when nothing has been imported', async () => {
    const { wrapper } = await open('/settings/imports')
    expect(wrapper.get('h1').text()).toBe('Imports')
    expect(wrapper.get('main').text()).toContain('Nothing has been imported yet.')
  })

  it('lists the batches with day, format, file, who and counts, and undoes an active one', async () => {
    server.batches = [batch(2, 'active'), batch(1, 'undone')]
    const { wrapper } = await open('/settings/imports')
    const items = wrapper.findAll('main li')
    expect(items[0]?.text()).toBe(
      'Oct 30, 2026Actual · export.zipBy Sam · 80 added, 0 matched Active Undo',
    )
    expect(items[1]?.text()).toContain('Undone')
    expect(buttons(wrapper)).toEqual(['Undo'])
    await wrapper.get('main button').trigger('click')
    await flushPromises()
    expect(server.undone).toEqual([{ id: 2, confirm: false }])
    expect(buttons(wrapper)).toEqual([])
    expect(wrapper.findAll('main li').map((li) => li.text().includes('Undone'))).toEqual([
      true,
      true,
    ])
  })

  it('asks first when rows were edited, and cancelling changes nothing', async () => {
    server.batches = [batch(2, 'active')]
    server.edited = 3
    const { wrapper } = await open('/settings/imports')
    await wrapper.get('main button').trigger('click')
    await flushPromises()
    expect(wrapper.get('[role="alert"]').text()).toBe('3 of its rows were edited.')
    expect(buttons(wrapper)).toEqual(['Undo anyway', 'Cancel'])
    await wrapper.findAll('main button')[1]?.trigger('click')
    expect(buttons(wrapper)).toEqual(['Undo'])
    expect(server.batches[0]?.state).toBe('active')

    await wrapper.get('main button').trigger('click')
    await flushPromises()
    await wrapper.findAll('main button')[0]?.trigger('click')
    await flushPromises()
    expect(server.undone).toEqual([
      { id: 2, confirm: false },
      { id: 2, confirm: false },
      { id: 2, confirm: true },
    ])
    expect(server.batches[0]?.state).toBe('undone')
  })

  it('shows what else goes wrong', async () => {
    server.batches = [batch(2, 'active')]
    const { wrapper } = await open('/settings/imports')
    server.batches = []
    await wrapper.get('main button').trigger('click')
    await flushPromises()
    expect(wrapper.get('[role="alert"]').text()).toBe("There's no such import.")
  })
})

describe('Settings › Profile', () => {
  const example = (wrapper: Wrapper) => wrapper.get('[data-testid="format-example"]').text()

  it('shows the saved name, and follows the browser until told otherwise', async () => {
    const { wrapper } = await open('/settings/profile')
    expect(wrapper.get<HTMLInputElement>('[name="display_name"]').element.value).toBe('Sam')
    expect(wrapper.get<HTMLInputElement>('#display_locale').element.value).toBe(
      'Browser default (English (United States) · en-US)',
    )
    expect(wrapper.get<HTMLSelectElement>('#week_start').element.value).toBe('')
    expect(wrapper.get('#week_start option').text()).toBe('Sunday, from the locale')
    expect(example(wrapper)).toBe(
      'Amounts look like −€1,234.56 and dates like Mar 1, 2026; weeks start on Sunday.',
    )
  })

  it('changes number and date formats at once when the locale changes to de-DE', async () => {
    const { wrapper } = await open('/settings/profile')
    await choose(wrapper, 'display_locale', 'german germany', 'German (Germany) · de-DE')
    expect(wrapper.get('#week_start option').text()).toBe('Monday, from the locale')
    await wrapper.get('form').trigger('submit')
    await flushPromises()
    expect(server.locale).toBe('de-DE')
    expect(wrapper.get('[role="status"]').text()).toBe('Saved.')
    expect(example(wrapper)).toBe(
      'Amounts look like −1.234,56\u00a0€ and dates like 01.03.2026; weeks start on Monday.',
    )
  })

  it("starts weeks on the chosen day, and goes back to the browser's ways", async () => {
    server.locale = 'de-DE'
    const { wrapper } = await open('/settings/profile')
    await wrapper.get('#week_start').setValue('6')
    await wrapper.get('form').trigger('submit')
    await flushPromises()
    expect(server.weekStart).toBe(6)
    expect(example(wrapper)).toContain('weeks start on Saturday')

    await choose(
      wrapper,
      'display_locale',
      'browser',
      'Browser default (English (United States) · en-US)',
    )
    await wrapper.get('#week_start').setValue('')
    await wrapper.get('form').trigger('submit')
    await flushPromises()
    expect([server.locale, server.weekStart]).toEqual([null, null])
    expect(example(wrapper)).toContain('−€1,234.56')
  })

  it('shows what the server refuses on its field', async () => {
    const { wrapper } = await open('/settings/profile')
    await choose(wrapper, 'display_locale', 'austria', 'German (Austria) · de-AT')
    await wrapper.get('form').trigger('submit')
    await flushPromises()
    expect(wrapper.get('#display_locale-error').text()).toBe('Choose a locale from the list.')
  })

  it("says so if the server can't be reached", async () => {
    const { wrapper } = await open('/settings/profile')
    serverDown()
    await wrapper.get('form').trigger('submit')
    await flushPromises()
    expect(wrapper.get('form [role="alert"]').text()).toBe("Can't reach the server.")
  })

  async function changePassword(wrapper: Wrapper, values: Record<string, string>) {
    const form = wrapper.findAll('form')[1]
    if (form === undefined) throw new Error('no password form')
    for (const [name, value] of Object.entries(values)) {
      await form.get(`[name="${name}"]`).setValue(value)
    }
    await form.trigger('submit')
    await flushPromises()
    return form
  }

  it('changes the password, given the current one', async () => {
    const { wrapper } = await open('/settings/profile')
    const fresh = 'a whole new passphrase'
    let form = await changePassword(wrapper, {
      current_password: 'not my password',
      password: fresh,
      password_again: fresh,
    })
    expect(form.get('#current_password-error').text()).toBe("That isn't your current password.")
    form = await changePassword(wrapper, {
      current_password: PASSWORD,
      password: fresh,
      password_again: `${fresh}!`,
    })
    expect(form.get('#password_again-error').text()).toBe("The passwords don't match.")

    form = await changePassword(wrapper, {
      current_password: PASSWORD,
      password: fresh,
      password_again: fresh,
    })
    expect(server.password).toBe(fresh)
    expect(form.get('[role="status"]').text()).toBe('Password changed.')
    expect(form.get<HTMLInputElement>('[name="current_password"]').element.value).toBe('')
  })

  it("says so if the server can't be reached to change the password", async () => {
    const { wrapper } = await open('/settings/profile')
    serverDown()
    const form = await changePassword(wrapper, {
      current_password: PASSWORD,
      password: 'a whole new passphrase',
      password_again: 'a whole new passphrase',
    })
    expect(form.get('[role="alert"]').text()).toBe("Can't reach the server.")
  })

  const html = document.documentElement
  const look = () => [html.dataset.palette, html.classList.contains('dark'), html.style.colorScheme]

  async function pick(wrapper: Wrapper, name: string, value: string) {
    await wrapper.get(`input[name="${name}"][value="${value}"]`).trigger('change')
    await flushPromises()
  }

  it("shows Deep blue until a palette is picked, and one it doesn't know as Deep blue", async () => {
    server.palette = 'not-a-palette'
    const { wrapper } = await open('/settings/profile')
    expect(look()).toEqual(['deep-blue', false, 'light'])
    expect(wrapper.get<HTMLInputElement>('input[value="deep-blue"]').element.checked).toBe(true)
    expect(
      wrapper.findAll('input[name="palette"]').map((input) => input.attributes('value')),
    ).toEqual(['slate-teal', 'sage', 'deep-blue', 'plum'])
  })

  it('changes the palette at once, saved to the profile and cached for the next load', async () => {
    const { wrapper } = await open('/settings/profile')
    await pick(wrapper, 'palette', 'plum')
    expect(server.palette).toBe('plum')
    expect(look()).toEqual(['plum', false, 'light'])
    expect(localStorage.getItem('saltcellar.palette')).toBe('plum')
  })

  it("goes back to the palette it had if the server can't be reached", async () => {
    server.palette = 'sage'
    const { wrapper } = await open('/settings/profile')
    serverDown()
    await pick(wrapper, 'palette', 'plum')
    expect(look()[0]).toBe('sage')
    expect(wrapper.get('[role="alert"]').text()).toBe("Can't reach the server.")
  })

  it('keeps light, dark or the system on this device, for this login', async () => {
    const { wrapper } = await open('/settings/profile')
    await pick(wrapper, 'mode', 'dark')
    expect(look()).toEqual(['deep-blue', true, 'dark'])
    expect(localStorage.getItem('saltcellar.mode.sam')).toBe('dark')
    expect(localStorage.getItem('saltcellar.mode')).toBe('dark')

    await pick(wrapper, 'mode', 'light')
    expect(look()).toEqual(['deep-blue', false, 'light'])

    // System follows the OS while the app is open.
    await pick(wrapper, 'mode', 'system')
    os.dark = true
    for (const listener of os.listeners) listener()
    expect(look()).toEqual(['deep-blue', true, 'dark'])
    os.dark = false
    for (const listener of os.listeners) listener()
    expect(look()).toEqual(['deep-blue', false, 'light'])
  })

  it('follows the system where the browser refuses storage', async () => {
    vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
      throw new DOMException('Storage is off', 'SecurityError')
    })
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new DOMException('Storage is off', 'SecurityError')
    })
    os.dark = true
    // Another login, so its mode is read afresh.
    server.username = 'alex'
    const { wrapper } = await open('/settings/profile')
    expect(wrapper.get<HTMLInputElement>('input[value="system"]').element.checked).toBe(true)
    await pick(wrapper, 'mode', 'light')
    expect(look()).toEqual(['deep-blue', false, 'light'])
    vi.restoreAllMocks()
    expect(localStorage.getItem('saltcellar.mode.alex')).toBe(null)
  })

  function everywhere(wrapper: Wrapper) {
    const button = wrapper.findAll('button').find((b) => b.text() === 'Log out everywhere')
    if (button === undefined) throw new Error('no Log out everywhere')
    return button
  }

  it('logs out everywhere and ends on the log-in page', async () => {
    const { router, wrapper } = await open('/settings/profile')
    await everywhere(wrapper).trigger('click')
    await flushPromises()
    expect(server.loggedIn).toBe(false)
    expect(router.currentRoute.value.path).toBe('/login')
    expect(router.currentRoute.value.query).toEqual({})
  })

  it("stays put and says so if the server can't be reached to log out everywhere", async () => {
    const { router, wrapper } = await open('/settings/profile')
    serverDown()
    await everywhere(wrapper).trigger('click')
    await flushPromises()
    expect(router.currentRoute.value.path).toBe('/settings/profile')
    expect(wrapper.text()).toContain("Can't reach the server.")
  })
})

describe('the reset link', () => {
  const TOKEN = 'ab'.repeat(32)

  beforeEach(() => {
    server.loggedIn = false
    server.resetToken = TOKEN
  })

  it('opens the set-new-password page, takes the token out of the address, and logs in', async () => {
    const { router, wrapper } = await open(`/reset-password#${TOKEN}`)
    expect(wrapper.get('h1').text()).toBe('Set a new password')
    expect(wrapper.find('nav').exists()).toBe(false)
    expect(router.currentRoute.value.fullPath).toBe('/reset-password')

    await submit(wrapper, { password: 'elevenchars', password_again: 'elevenchars' })
    expect(wrapper.get('#password-error').text()).toBe('Use at least 12 characters.')

    const fresh = 'a whole new passphrase'
    await submit(wrapper, { password: fresh, password_again: fresh })
    expect(server.password).toBe(fresh)
    expect(router.currentRoute.value.path).toBe('/transactions')
    expect(wrapper.get('h1').text()).toBe('Transactions')
  })

  it('says a used or expired link is dead, and offers to log in', async () => {
    server.resetToken = undefined
    const { wrapper } = await open(`/reset-password#${TOKEN}`)
    expect(wrapper.find('form').exists()).toBe(false)
    expect(wrapper.get('[role="alert"]').text()).toBe(
      'This reset link has expired or was already used. Ask for a new one.',
    )
    expect(wrapper.get('main a').attributes('href')).toBe('/login')
  })

  it('says so when the link dies while the page is open', async () => {
    const { wrapper } = await open(`/reset-password#${TOKEN}`)
    server.resetToken = undefined
    const fresh = 'a whole new passphrase'
    await submit(wrapper, { password: fresh, password_again: fresh })
    expect(wrapper.find('form').exists()).toBe(false)
    expect(wrapper.get('[role="alert"]').text()).toContain('This reset link has expired')
  })

  it('says so when the address has no token', async () => {
    const { wrapper } = await open('/reset-password')
    expect(wrapper.get('[role="alert"]').text()).toBe(
      'This address has no reset link in it. Copy the whole link again.',
    )
  })

  it("still offers the form if the server can't be asked about the link", async () => {
    serverDown()
    const { wrapper } = await open(`/reset-password#${TOKEN}`)
    expect(wrapper.find('form').exists()).toBe(true)
    expect(wrapper.get('form [role="alert"]').text()).toBe("Can't reach the server.")
  })
})

describe('Settings › Categories', () => {
  const buttons = (wrapper: Awaited<ReturnType<typeof open>>['wrapper']) =>
    wrapper
      .get('main')
      .findAll('button')
      .map((button) => button.text())

  it('offers the starter set or an empty start while there are none, and writes the starters', async () => {
    const { wrapper } = await open('/categories')
    expect(buttons(wrapper)).toEqual(['Use starter categories', 'Start empty'])
    const starter = wrapper.findAll('button').find((b) => b.text() === 'Use starter categories')
    await starter?.trigger('click')
    await flushPromises()
    expect(wrapper.findAll('main h2').map((h) => h.text())).toEqual(['Food', 'Hidden'])
    expect(wrapper.get('main').text()).toContain('Groceries')
    expect(wrapper.get('main').text()).toMatch(/Pets\s+· group, 0 categories/)
  })

  it('starts empty with a way to add a group, and names a taken name', async () => {
    const { wrapper } = await open('/categories')
    await wrapper
      .findAll('button')
      .find((b) => b.text() === 'Start empty')
      ?.trigger('click')
    await wrapper
      .findAll('button')
      .find((b) => b.text() === '+ Group')
      ?.trigger('click')
    await wrapper.get('#new-group-name').setValue('Income')
    await wrapper.get('select[aria-label="Kind"]').setValue('income')
    await wrapper.get('form').trigger('submit')
    await flushPromises()
    expect(wrapper.findAll('main h2').map((h) => h.text())).toEqual(['Income'])
    expect(wrapper.get('main').text()).toContain('Income')

    await wrapper
      .findAll('button')
      .find((b) => b.text() === '+ Group')
      ?.trigger('click')
    await wrapper.get('#new-group-name').setValue('Income')
    await wrapper.get('form').trigger('submit')
    await flushPromises()
    expect(wrapper.get('[role="alert"]').text()).toBe("There's already a group called Income.")
  })
})

describe('Accounts', () => {
  const fake = fakeAccount

  beforeEach(() => {
    server.accounts = [
      fake(1, {
        name: 'Everyday checking',
        institution: 'Fake Bank',
        balance_minor: 2_145_801,
        app_balance_minor: 2_145_801,
        opening_balance_minor: 150_000,
        rows: 42,
        last_transaction_date: '2026-10-01',
      }),
      fake(2, { name: 'Old checking', closed: true }),
      fake(3, {
        name: 'Brokerage',
        type: 'investment',
        role: 'tracking',
        balances_only: true,
        balance_minor: 1_000_000,
        app_balance_minor: null,
        opening_balance_minor: null,
        opening_date: null,
      }),
    ]
  })

  it('offers the import while there are none', async () => {
    server.accounts = []
    const { wrapper } = await open('/accounts')
    expect(wrapper.get('main').text()).toContain('No accounts yet.')
    const link = wrapper.get('main').get('a')
    expect([link.text(), link.attributes('href')]).toEqual(['Import from Actual', '/import'])
  })

  it('groups them on phones and tables them on desktops, in the household currency', async () => {
    const { wrapper } = await open('/accounts')
    const groups = wrapper.findAll('main section')
    expect(groups.map((g) => [g.get('h2').text(), g.findAll('li').map((li) => li.text())])).toEqual(
      [
        ['Budgeted', ['Everyday checkingChecking€21,458.01']],
        ['Tracking', ['BrokerageInvestment€10,000.00']],
        ['Closed', ['Old checkingChecking€0.00']],
      ],
    )
    const rows = wrapper.get('table[aria-label="Accounts"]').findAll('tbody tr')
    expect(rows.map((row) => row.findAll('th, td').map((cell) => cell.text()))).toEqual([
      ['Everyday checking', 'Fake Bank', 'Checking', 'Budgeted', '€21,458.01', 'Oct 1, 2026'],
      ['Brokerage', '—', 'Investment', 'Tracking', '€10,000.00', '—'],
      ['Old checkingClosed', '—', 'Checking', 'Budgeted', '€0.00', '—'],
    ])
  })

  it('marks an account whose bank needs attention with a ⚠, and says why on its screen', async () => {
    server.accounts = [
      fake(1, {
        name: 'Demo Savings',
        connection_id: 7,
        balance_entry: 'bank',
        sync: {
          state: 'needs_reconnecting',
          message: 'Demo Credit Union needs you to sign in again.',
          days: null,
          last_refreshed_at: '2026-10-22T09:00:00Z',
          fix: true,
        },
      }),
      fake(2, {
        name: 'Demo Checking',
        connection_id: 7,
        balance_entry: 'bank',
        sync: {
          state: 'stale',
          message: 'Data is 3 days old.',
          days: 3,
          last_refreshed_at: '2026-10-25T09:00:00Z',
          fix: false,
        },
      }),
    ]
    const { wrapper } = await open('/accounts')
    const marked = (name: string) =>
      wrapper
        .findAll('main li')
        .find((li) => li.text().includes(name))
        ?.find('[aria-label="Needs attention"]')
        .exists()
    expect(marked('Demo Savings')).toBe(true)
    // Stale data is quiet.
    expect(marked('Demo Checking')).toBe(false)

    await wrapper.get('main li a').trigger('click')
    await flushPromises()
    const sync = wrapper.get('[data-testid="account-sync"]')
    expect(sync.text()).toContain('Needs attention. Demo Credit Union needs you to sign in again.')
    expect(sync.text()).toContain('Fix at SimpleFIN ↗')
    expect(sync.text()).toContain('Done, sync now')
    // A synced account with rows takes its balance from the bank.
    expect(wrapper.findAll('main button').map((b) => b.text())).not.toContain('Update balance')
  })

  it('offers Update balance on a balances-only account whose bank link is broken', async () => {
    server.accounts = [
      fake(1, {
        name: 'Demo Brokerage',
        balances_only: true,
        connection_id: 7,
        balance_entry: 'manual',
        sync: {
          state: 'stale',
          message: 'Data is 4 days old.',
          days: 4,
          last_refreshed_at: '2026-10-24T09:00:00Z',
          fix: false,
        },
      }),
    ]
    const { wrapper } = await open('/accounts/1')
    expect(wrapper.get('[data-testid="account-sync"]').text()).toContain(
      'Stale. Data is 4 days old.',
    )
    expect(wrapper.findAll('main button').map((b) => b.text())).toContain('Update balance')
  })

  it('opens an account with its balances and a link to its transactions', async () => {
    const { router, wrapper } = await open('/accounts')
    await wrapper.get('main li a').trigger('click')
    await flushPromises()
    expect(router.currentRoute.value.path).toBe('/accounts/1')
    expect(wrapper.get('h2').text()).toBe('Everyday checking')
    expect(wrapper.get('main section p').text()).toBe('Checking · Budgeted · Fake Bank')
    const figures = wrapper
      .get('dl')
      .findAll('dt, dd')
      .map((cell) => cell.text())
    expect(figures).toEqual([
      'Balance',
      '€21,458.01',
      "App's balance",
      '€21,458.01',
      'Opening balance',
      '€1,500.00 on Dec 31, 2025',
      'Transactions',
      '42',
    ])
    const link = wrapper.findAll('main a').find((a) => a.text() === 'See transactions')
    expect(link?.attributes('href')).toBe('/transactions?account=1')
  })

  it('shows a balances-only account with its balance and no transactions', async () => {
    const { wrapper } = await open('/accounts/3')
    expect(
      wrapper
        .get('dl')
        .findAll('dt, dd')
        .map((cell) => cell.text()),
    ).toEqual(['Balance', '€10,000.00'])
    expect(wrapper.get('main').text()).toContain('Balances only')
    expect(wrapper.findAll('main a').map((a) => a.text())).toEqual(['← All accounts'])
  })

  it('says so for an account that is not there', async () => {
    const { wrapper } = await open('/accounts/9')
    expect(wrapper.get('[role="alert"]').text()).toBe("There's no such account.")
  })
})

describe('Transactions', () => {
  const account = (id: number, name: string): Account => ({
    id,
    name,
    institution: null,
    type: 'checking',
    role: 'budgeted',
    closed: false,
    in_net_worth: true,
    balances_only: false,
    connection_id: null,
    balance_entry: 'manual',
    sync: null,
    balance_minor: 0,
    app_balance_minor: 0,
    opening_balance_minor: 0,
    opening_date: '2025-12-31',
    rows: 0,
    last_transaction_date: null,
    drift: { sign_corrected: false, bank_comparison: null, flag: null, adjustments: [] },
  })
  const fake = (id: number, fields: Partial<Transaction>): Transaction => ({
    id,
    date: '2026-01-05',
    amount_minor: -1250,
    status: 'posted',
    payee: 'Corner Market',
    raw_description: `CORNER MKT ${String(id)}`,
    account_id: 1,
    account: 'Checking',
    category_id: null,
    category: null,
    split: false,
    split_categories: 0,
    transfer_account: null,
    transfer_account_id: null,
    manual: false,
    sync_flag: null,
    tags: [],
    memo: null,
    splits: [],
    source: 'import',
    categorization_reason: null,
    import_batch: { id: 1, file_name: 'export.zip', imported_at: '2026-02-01T10:00:00Z' },
    undecided: false,
    excluded: false,
    flagged_against: null,
    ...fields,
  })

  beforeEach(() => {
    server.transactions = [
      fake(5, {
        category_id: 1,
        category: 'Groceries',
        tags: ['trip'],
        categorization_reason: 'From Actual: Groceries',
      }),
      fake(4, { payee: null, raw_description: 'REFUND 0042', amount_minor: 4000 }),
      fake(3, {
        date: '2026-01-03',
        amount_minor: -12_000,
        account: 'Card',
        memo: 'Big shop\nSplit in Actual: Groceries -80.00; Dining out -40.00',
      }),
      fake(2, {
        date: '2026-01-02',
        status: 'pending',
        split: true,
        split_categories: 2,
        source: 'provider',
        import_batch: null,
        splits: [
          { category_id: 1, category: 'Groceries', amount_minor: -800, memo: 'food' },
          { category_id: 2, category: 'Dining out', amount_minor: -450, memo: null },
        ],
      }),
    ]
  })

  it('lists them by day on phones, with money in marked plus', async () => {
    const { wrapper } = await open('/transactions')
    const days = wrapper.findAll('main section')
    expect(days.map((d) => [d.get('h2').text(), d.findAll('li').map((li) => li.text())])).toEqual([
      [
        'Jan 5, 2026',
        ['Corner Market Groceries−€12.50Checking', 'REFUND 0042 Uncategorized+€40.00Checking'],
      ],
    ])
  })

  it('tables them on desktops, and loads more at the end', async () => {
    const { wrapper } = await open('/transactions')
    const table = wrapper.get('table[aria-label="Transactions"]')
    expect(table.findAll('th').map((th) => th.text())).toEqual([
      'Date',
      'Payee',
      'Category',
      'Account',
      'Amount',
      'Tags',
    ])
    const cells = () =>
      table.findAll('tbody tr').map((row) => row.findAll('td').map((cell) => cell.text()))
    expect(cells()).toEqual([
      ['Jan 5, 2026', 'Corner Market', 'Groceries', 'Checking', '−€12.50', 'trip'],
      ['Jan 5, 2026', 'REFUND 0042', 'Uncategorized', 'Checking', '+€40.00', ''],
    ])
    const more = wrapper.findAll('main button').find((b) => b.text() === 'Load more')
    await more?.trigger('click')
    await flushPromises()
    expect(cells().map((row) => [row[1], row[2], row[4]])).toEqual([
      ['Corner Market', 'Groceries', '−€12.50'],
      ['REFUND 0042', 'Uncategorized', '+€40.00'],
      ['Corner Market', 'Uncategorized', '−€120.00'],
      ['Corner Market', 'Split · 2 categories', '−€12.50'],
    ])
    expect(wrapper.findAll('main button').map((b) => b.text())).not.toContain('Load more')
    expect(wrapper.findAll('main section').map((d) => d.get('h2').text())).toEqual([
      'Jan 5, 2026',
      'Jan 3, 2026',
      'Jan 2, 2026',
    ])
  })

  it('opens one in full, and closes it again', async () => {
    const { router, wrapper } = await open('/transactions')
    await wrapper.get('main li a').trigger('click')
    await flushPromises()
    expect(router.currentRoute.value.path).toBe('/transactions/5')
    const detail = wrapper.get('aside')
    expect(detail.get('h2').text()).toBe('Corner Market')
    expect(detail.text()).toContain('−€12.50')
    const pairs = detail.findAll('dt').map((dt, i) => [dt.text(), detail.findAll('dd')[i]?.text()])
    expect(pairs).toEqual([
      ['Date', 'Jan 5, 2026'],
      ['Account', 'Checking'],
      ['Payee', 'Corner Market'],
      ['Bank description', 'CORNER MKT 5'],
      ['Category', 'Groceries'],
      ['Memo', '—'],
      ['Tags', 'trip'],
      ['Status', 'Posted'],
      ['Source', 'Import'],
      ['In budgets', 'Counted'],
      ['Categorized', 'From Actual: Groceries'],
      ['Import', 'export.zip, Feb 1, 2026'],
    ])
    const row = wrapper.get('table tbody tr[aria-current="true"]')
    expect(row.text()).toContain('Corner Market')
    await detail.get('button').trigger('click')
    await flushPromises()
    expect(router.currentRoute.value.path).toBe('/transactions')
    expect(wrapper.find('aside').exists()).toBe(false)
  })

  it('shows the split lines, the memo and where it came from', async () => {
    const { wrapper } = await open('/transactions/2')
    const detail = wrapper.get('aside')
    expect(detail.get('h2').text()).toBe('Corner Market')
    expect(
      detail
        .get('ul[aria-label="Split lines"]')
        .findAll('li')
        .map((li) => li.text()),
    ).toEqual(['Groceries · food−€8.00', 'Dining out −€4.50'])
    const text = detail.text()
    expect(text).toContain('Pending')
    expect(text).toContain('Bank')
    expect(text).not.toContain('export.zip')
  })

  it('deletes a bank row only after a warning that offers excluding it instead', async () => {
    const { router, wrapper } = await open('/transactions/2')
    const button = (name: string) => {
      const found = wrapper
        .get('aside')
        .findAll('button')
        .find((b) => b.text() === name)
      if (found === undefined) throw new Error(`no ${name} button`)
      return found
    }
    const named = () =>
      wrapper
        .get('aside')
        .findAll('button')
        .map((b) => b.text())

    await button('Delete').trigger('click')
    expect(wrapper.get('aside [role="alertdialog"]').text()).toContain(
      "The bank still has it. Once deleted, syncing won't bring it back.",
    )
    await button('Exclude from budgets instead').trigger('click')
    await flushPromises()
    expect(server.transactions.find((t) => t.id === 2)?.excluded).toBe(true)
    // The lists and payees reload before it closes.
    await vi.waitFor(() => {
      expect(wrapper.find('aside [role="alertdialog"]').exists()).toBe(false)
    })
    expect(wrapper.get('aside dl').text()).toContain('Excluded')

    // Already excluded: the warning only offers to delete or cancel.
    await button('Delete').trigger('click')
    expect(named()).not.toContain('Exclude from budgets instead')
    await button('Cancel').trigger('click')
    expect(wrapper.find('aside [role="alertdialog"]').exists()).toBe(false)
    await button('Count it again').trigger('click')
    await flushPromises()
    expect(server.transactions.find((t) => t.id === 2)?.excluded).toBe(false)

    await button('Delete').trigger('click')
    await button('Delete').trigger('click')
    await flushPromises()
    expect(server.transactions.map((t) => t.id)).not.toContain(2)
    expect(router.currentRoute.value.path).toBe('/transactions')
  })

  it('offers no Delete for a row from a file', async () => {
    const { wrapper } = await open('/transactions/5')
    expect(
      wrapper
        .get('aside')
        .findAll('button')
        .map((b) => b.text()),
    ).not.toContain('Delete')
  })

  it('names the other account in a transfer leg, in the list and the detail', async () => {
    server.transactions.unshift(
      fake(9, { date: '2026-01-06', amount_minor: -5000, transfer_account: 'Savings' }),
    )
    const { wrapper } = await open('/transactions/9')
    const detail = wrapper.get('aside')
    expect(detail.get('dl').text()).toContain('Transfer to Savings')
    expect(wrapper.get('main').text()).toContain('Transfer to Savings')
  })

  it("shows a fallback split's Actual split in its memo, and a payee-less row's bank text", async () => {
    let { wrapper } = await open('/transactions/3')
    expect(wrapper.get('aside').text()).toContain(
      'Big shop\nSplit in Actual: Groceries -80.00; Dining out -40.00',
    )
    ;({ wrapper } = await open('/transactions/4'))
    expect(wrapper.get('aside h2').text()).toBe('REFUND 0042')
    expect(wrapper.get('aside').text()).toContain('+€40.00')
  })

  it('closes the open one on Escape', async () => {
    const { router } = await open('/transactions/5')
    globalThis.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))
    await flushPromises()
    expect(router.currentRoute.value.path).toBe('/transactions')
  })

  it('keeps the search and filters in the address, so reloading it keeps them', async () => {
    server.accounts = [account(1, 'Checking'), account(2, 'Card')]
    server.groups = [
      {
        id: 1,
        name: 'Food',
        kind: 'expense',
        hidden: false,
        categories: [{ id: 1, name: 'Groceries', hidden: false }],
      },
    ]
    const { wrapper } = await open(
      '/transactions?q=refund&account=1&category=uncategorized&from=2026-01-01&to=2026-01-31&tag=2&undecided=true',
    )
    expect(server.listedWith).toEqual({
      q: 'refund',
      account: '1',
      category: 'uncategorized',
      from: '2026-01-01',
      to: '2026-01-31',
      tag: '2',
      undecided: 'true',
    })
    expect(wrapper.get<HTMLInputElement>('input[type="search"]').element.value).toBe('refund')
    expect(wrapper.get<HTMLSelectElement>('select[aria-label="Account"]').element.value).toBe('1')
    expect(wrapper.get<HTMLSelectElement>('select[aria-label="Category"]').element.value).toBe(
      'uncategorized',
    )
    expect(wrapper.get<HTMLSelectElement>('select[aria-label="Tag"]').element.value).toBe('2')
    const chips = wrapper.findAll('[role="group"] button')
    expect(chips.map((b) => b.text())).toEqual([
      'Jan 1, 2026 – Jan 31, 2026',
      'From Actual, undecided',
      'Auto-categorized',
      'Imported, uncategorized',
      'Needs a look',
      'Recently dropped by bank',
      'Clear all',
    ])
    expect(chips[1]?.attributes('aria-pressed')).toBe('true')
    expect(wrapper.findAll('table tbody tr').map((row) => row.text())).toEqual([
      expect.stringContaining('REFUND 0042'),
    ])
  })

  it('searches on Enter, and filters by the chips', async () => {
    server.accounts = [account(1, 'Checking'), account(2, 'Card')]
    const { router, wrapper } = await open('/transactions')
    expect(wrapper.get<HTMLSelectElement>('select[aria-label="Account"]').text()).toBe(
      'Any accountCheckingCard',
    )
    const search = wrapper.get('input[type="search"]')
    await search.setValue('  refund ')
    await search.trigger('keydown', { key: 'Enter' })
    await flushPromises()
    expect(router.currentRoute.value.fullPath).toBe('/transactions?q=refund')
    expect(server.listedWith).toEqual({ q: 'refund' })
    expect(wrapper.findAll('table tbody tr')).toHaveLength(1)

    await wrapper.get('select[aria-label="Account"]').setValue('2')
    await flushPromises()
    expect(router.currentRoute.value.query).toEqual({ q: 'refund', account: '2' })
    expect(wrapper.text()).toContain('No transactions match.')

    const chip = (text: string) => wrapper.findAll('main button').find((b) => b.text() === text)
    await chip('From Actual, undecided')?.trigger('click')
    await flushPromises()
    expect(router.currentRoute.value.query).toEqual({
      q: 'refund',
      account: '2',
      undecided: 'true',
    })
    await chip('From Actual, undecided')?.trigger('click')
    await flushPromises()
    expect(router.currentRoute.value.query).toEqual({ q: 'refund', account: '2' })

    await chip('Any date')?.trigger('click')
    await wrapper.get('#transaction-dates input[type="date"]').setValue('2026-01-04')
    await flushPromises()
    expect(router.currentRoute.value.query).toEqual({
      q: 'refund',
      account: '2',
      from: '2026-01-04',
    })
    expect(chip('From Jan 4, 2026')).toBeDefined()
    const ends = wrapper.findAll('#transaction-dates input[type="date"]')
    await ends[1]?.setValue('2026-01-05')
    await flushPromises()
    expect(router.currentRoute.value.query).toMatchObject({ to: '2026-01-05' })
    await wrapper.get('#transaction-dates button').trigger('click')
    await flushPromises()
    expect(router.currentRoute.value.query).toEqual({ q: 'refund', account: '2' })

    await chip('Clear all')?.trigger('click')
    await flushPromises()
    expect(router.currentRoute.value.fullPath).toBe('/transactions')
    expect(wrapper.get<HTMLInputElement>('input[type="search"]').element.value).toBe('')
    expect(wrapper.findAll('table tbody tr')).toHaveLength(2)
  })

  it('opens what a spent amount links to, says why, and lets each part go', async () => {
    server.groups = [
      {
        id: 1,
        name: 'Food',
        kind: 'expense',
        hidden: false,
        categories: [
          { id: 1, name: 'Groceries', hidden: false },
          { id: 2, name: 'Water', hidden: false },
        ],
      },
    ]
    const { router, wrapper } = await open('/transactions?group=1&except=2&counted=true')
    expect(server.listedWith).toEqual({ group: '1', except: '2', counted: 'true' })
    expect(wrapper.get('[role="note"]').text()).toContain('several months: Water.')

    await wrapper.get('select[aria-label="Category"]').setValue('1')
    await flushPromises()
    expect(router.currentRoute.value.query).toEqual({ category: '1', counted: 'true' })

    await router.replace('/transactions?group=1&except=2&counted=true')
    await flushPromises()
    await wrapper.get('button[aria-label="Remove group filter: Food"]').trigger('click')
    await flushPromises()
    expect(router.currentRoute.value.query).toEqual({ counted: 'true' })

    await wrapper.get('button[aria-label="Remove filter: Counts in budgets"]').trigger('click')
    await flushPromises()
    expect(router.currentRoute.value.query).toEqual({})
    expect(wrapper.find('[role="note"]').exists()).toBe(false)
  })

  it('searches once typing stops', async () => {
    vi.useFakeTimers()
    try {
      const { router, wrapper } = await open('/transactions')
      await wrapper.get('input[type="search"]').setValue('corner')
      expect(router.currentRoute.value.query).toEqual({})
      await vi.advanceTimersByTimeAsync(300)
      expect(router.currentRoute.value.query).toEqual({ q: 'corner' })
    } finally {
      vi.useRealTimers()
    }
  })

  it('narrows to a payee and marks its likely slips, from a history link', async () => {
    server.payees = [{ id: 7, name: 'Demo Station', review_mode: 'auto', look_alikes: [] }]
    server.slips = [
      {
        payee_id: 7,
        payee: 'Demo Station',
        usual_category_id: 11,
        usual_rows: 4,
        categorized_rows: 5,
        flagged: [{ id: 5, date: '2026-01-05', amount_minor: -1250, category_id: 12 }],
      },
    ]
    const { router, wrapper } = await open('/transactions?payee=7&likely_slips=true')
    expect(server.listedWith).toEqual({ payee: '7' })
    const marked = wrapper
      .findAll('table tbody tr')
      .map((row) => row.text().includes('Likely slip'))
    expect(marked).toEqual([true, false])
    await wrapper.get('[aria-label="Remove payee filter: Demo Station"]').trigger('click')
    await flushPromises()
    expect(router.currentRoute.value.fullPath).toBe('/transactions')
    expect(wrapper.text()).not.toContain('Likely slip')
  })

  it('opens and closes one without losing the filters', async () => {
    const { router, wrapper } = await open('/transactions?q=corner')
    await wrapper.get('main li a').trigger('click')
    await flushPromises()
    expect(router.currentRoute.value.fullPath).toBe('/transactions/5?q=corner')
    await wrapper.get('aside button').trigger('click')
    await flushPromises()
    expect(router.currentRoute.value.fullPath).toBe('/transactions?q=corner')
  })

  it('says so for a transaction that is not there', async () => {
    const { wrapper } = await open('/transactions/9')
    expect(wrapper.get('aside [role="alert"]').text()).toBe("There's no such transaction.")
    expect(wrapper.get('aside h2').text()).toBe('Transaction')
  })
})

describe('From Actual, undecided', () => {
  const row = (id: number, payee: string, amount: number): Transaction => ({
    id,
    date: '2026-01-05',
    amount_minor: amount,
    status: 'posted',
    payee,
    raw_description: payee.toUpperCase(),
    account_id: 1,
    account: 'Checking',
    category_id: null,
    category: null,
    split: false,
    split_categories: 0,
    transfer_account: null,
    transfer_account_id: null,
    manual: false,
    sync_flag: null,
    tags: [],
    memo: null,
    splits: [],
    source: 'import',
    categorization_reason: null,
    import_batch: { id: 1, file_name: 'export.zip', imported_at: '2026-02-01T10:00:00Z' },
    undecided: true,
    excluded: false,
    flagged_against: null,
  })

  beforeEach(() => {
    server.groups = [
      {
        id: 1,
        name: 'Food',
        kind: 'expense',
        hidden: false,
        categories: [
          { id: 11, name: 'Groceries', hidden: false },
          { id: 12, name: 'Secret', hidden: true },
        ],
      },
    ]
    server.transactions = [row(3, 'Pet Shop', -2000), row(2, 'Bakery', -500), row(1, 'Vet', -7000)]
    server.undecided = [
      { actual_category: 'Pets', ids: [3, 1] },
      { actual_category: 'Treats', ids: [2] },
    ]
  })

  const labels = (wrapper: Awaited<ReturnType<typeof open>>['wrapper']) =>
    wrapper
      .get('main')
      .findAll('a')
      .map((a) => a.text())

  describe('Review', () => {
    const payee = (wrapper: Awaited<ReturnType<typeof open>>['wrapper']) =>
      wrapper.get('article h2').text()
    /** Past the moment a new card ignores presses. */
    const settled = async () => {
      vi.advanceTimersByTime(400)
      await flushPromises()
    }
    beforeEach(() => {
      vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
    })
    const suggested = { category_id: 11, category: 'Groceries', confidence: 66 }

    it('shows one waiting row and why, and a pick brings up the next, then says so', async () => {
      server.reviewing = [3, 2]
      server.suggestions = [suggested]
      const { wrapper } = await open('/review')
      const card = wrapper.get('article')
      expect(payee(wrapper)).toBe('Pet Shop')
      expect(card.text()).toContain('PET SHOP')
      expect(card.text()).toContain('Checking')
      expect(card.text()).toContain('new payee')
      expect(card.get('a').attributes('href')).toBe('/transactions/3')
      const button = card.get('[role="group"] button')
      expect(button.text()).toBe('Groceries66% confidence')

      await settled()
      // A second press while the first saves does nothing, nor one that lands on the next card.
      await button.trigger('click')
      await button.trigger('click')
      await flushPromises()
      expect(server.decided).toEqual([{ id: 3, category_id: 11 }])
      expect(payee(wrapper)).toBe('Bakery')
      await wrapper.get('article [role="group"] button').trigger('click')
      await flushPromises()
      expect(server.decided).toHaveLength(1)

      await settled()
      await wrapper.get('article [role="group"] button').trigger('click')
      await flushPromises()
      expect(wrapper.find('article').exists()).toBe(false)
      expect(wrapper.get('main').text()).toContain('Nothing to review.')
    })

    describe('Make a rule?', () => {
      const card = 'section[aria-label="Make a rule"]'
      type Wrapper = Awaited<ReturnType<typeof open>>['wrapper']
      const press = async (wrapper: Wrapper, name: string) => {
        await wrapper
          .findAll(`${card} button`)
          .find((button) => button.text() === name)
          ?.trigger('click')
        await flushPromises()
      }
      /** Pet Shop's pick brings a suggestion, with Bakery next. */
      async function picked() {
        server.reviewing = [3, 2]
        server.suggestions = [suggested]
        server.payees = [{ id: 1, name: 'Pet Shop', review_mode: 'auto', look_alikes: [] }]
        server.brings = {
          id: 5,
          payee_id: 1,
          conditions: [{ type: 'payee_is', payee_id: 1 }],
          actions: [{ type: 'set_category', category_id: 11 }],
          drops_always_review: false,
        }
        const { wrapper } = await open('/review')
        await settled()
        await wrapper.get('article [role="group"] button').trigger('click')
        await flushPromises()
        expect(wrapper.find('article').exists()).toBe(false)
        expect(wrapper.get(card).text()).toContain('Make a rule?If payee is Pet Shop')
        expect(wrapper.get(card).text()).toContain('Then set category to Groceries')
        // The second half of a double press does nothing.
        await press(wrapper, 'Dismiss')
        expect(wrapper.find(card).exists()).toBe(true)
        await settled()
        return wrapper
      }

      it('comes before the next transaction, and Accept opens the rule filled in', async () => {
        const wrapper = await picked()
        await press(wrapper, 'Accept')
        const name = () => wrapper.get(`${card} input[name="rule-name"]`).element
        expect((name() as HTMLInputElement).value).toBe('Pet Shop: Groceries')
        // The pick can't be undone under the form; put away, the question is back.
        const undo = wrapper.get('[aria-label^="Undo"]')
        expect(undo.attributes('disabled')).toBeDefined()
        await press(wrapper, 'Cancel')
        expect(wrapper.get(card).text()).toContain('Make a rule?')
        expect(undo.attributes('disabled')).toBeUndefined()

        await press(wrapper, 'Accept')
        await wrapper.get(`${card} form`).trigger('submit')
        await flushPromises()
        expect(server.accepted).toEqual([
          {
            name: 'Pet Shop: Groceries',
            conditions: [{ type: 'payee_is', payee_id: 1 }],
            actions: [{ type: 'set_category', category_id: 11 }],
          },
        ])
        expect(wrapper.text()).toContain(
          'Saved Pet Shop: Groceries. It changes no past transactions.',
        )
        expect(payee(wrapper)).toBe('Bakery')
      })

      it('is dismissed, or left for later, and brings up the next transaction', async () => {
        const dismissed = await picked()
        await press(dismissed, 'Dismiss')
        expect(server.ruleSuggestions).toEqual([])
        expect(dismissed.text()).toContain('Suggestion dismissed.')
        expect(payee(dismissed)).toBe('Bakery')
        dismissed.unmount()

        const later = await picked()
        await press(later, 'Later')
        expect(server.ruleSuggestions).toHaveLength(1)
        expect(payee(later)).toBe('Bakery')
        // One that waits already isn't offered again.
        await settled()
        await later.get('article [role="group"] button').trigger('click')
        await flushPromises()
        expect(later.find(card).exists()).toBe(false)
        expect(later.text()).toContain('Nothing to review.')
      })

      it('goes when the pick is undone, or when it was settled elsewhere', async () => {
        const undone = await picked()
        await undone.get('[aria-label^="Undo"]').trigger('click')
        await flushPromises()
        expect(undone.find(card).exists()).toBe(false)
        expect(payee(undone)).toBe('Pet Shop')
        undone.unmount()

        const settledElsewhere = await picked()
        server.ruleSuggestions = []
        await press(settledElsewhere, 'Dismiss')
        expect(settledElsewhere.text()).toContain("This suggestion isn't waiting anymore.")
        expect(payee(settledElsewhere)).toBe('Bakery')
        settledElsewhere.unmount()

        const whileEditing = await picked()
        await press(whileEditing, 'Accept')
        server.ruleSuggestions = []
        await whileEditing.get(`${card} form`).trigger('submit')
        await flushPromises()
        expect(whileEditing.get(`${card} [role="alert"]`).text()).toBe(
          "This suggestion isn't waiting anymore.",
        )
        await press(whileEditing, 'Cancel')
        expect(whileEditing.find(card).exists()).toBe(false)
        expect(payee(whileEditing)).toBe('Bakery')
      })

      it('shows in a transaction’s detail after a change there', async () => {
        const review = await picked()
        await press(review, 'Later')
        review.unmount()
        server.brings = server.ruleSuggestions[0] && { ...server.ruleSuggestions[0], id: 6 }
        server.transactions = server.transactions.map((t) => ({ ...t, category_id: null }))
        const { wrapper } = await open('/transactions/3')
        // The one that waits already isn't offered here.
        expect(wrapper.find(card).exists()).toBe(false)
        await wrapper.get('aside form select').setValue('11')
        await wrapper.get('aside form').trigger('submit')
        await flushPromises()
        expect(wrapper.get(card).text()).toContain('If payee is Pet Shop')
        await settled()
        // Dismissing one may bring the payee's next, which waits in the list.
        server.brings = server.ruleSuggestions[0] && { ...server.ruleSuggestions[0], id: 7 }
        await press(wrapper, 'Dismiss')
        await settled()
        expect(wrapper.find(card).exists()).toBe(false)
        expect(wrapper.get('aside').text()).toContain('Suggestion dismissed.')
        expect(server.ruleSuggestions.map(({ id }) => id)).toEqual([5, 7])
      })
    })

    it('keeps its card when an older row turns up', async () => {
      server.reviewing = [2]
      const { queryClient, wrapper } = await open('/review')
      expect(payee(wrapper)).toBe('Bakery')
      server.reviewing = [3, 2]
      await queryClient.invalidateQueries()
      await flushPromises()
      expect(payee(wrapper)).toBe('Bakery')
    })

    it('says why a pick failed and keeps the row, or moves on when the row is gone', async () => {
      server.reviewing = [3, 2]
      server.suggestions = [suggested]
      const { wrapper } = await open('/review')
      await settled()
      vi.stubGlobal(
        'fetch',
        vi.fn((request: Request) =>
          request.method === 'PUT' ? error(409, 'refused', 'Not now.') : answer(request),
        ),
      )
      await wrapper.get('article [role="group"] button').trigger('click')
      await flushPromises()
      expect(payee(wrapper)).toBe('Pet Shop')
      expect(wrapper.get('article [role="alert"]').text()).toBe('Not now.')

      serverUp()
      server.transactions = server.transactions.filter(({ id }) => id !== 3)
      await wrapper.get('article [role="group"] button').trigger('click')
      await flushPromises()
      expect(server.decided).toEqual([])
      expect(payee(wrapper)).toBe('Bakery')
      expect(wrapper.find('[role="alert"]').exists()).toBe(false)
    })

    it('moves on after a saved pick even when the inbox cannot reload', async () => {
      server.reviewing = [3, 2]
      server.suggestions = [suggested]
      const { wrapper } = await open('/review')
      await settled()
      vi.stubGlobal(
        'fetch',
        vi.fn((request: Request) =>
          request.method === 'PUT' ? answer(request) : error(500, 'internal', 'Broken.'),
        ),
      )
      await wrapper.get('article [role="group"] button').trigger('click')
      // The reload is tried four times, over seven seconds.
      await vi.advanceTimersByTimeAsync(8000)
      await flushPromises()
      expect(server.decided).toHaveLength(1)
      expect(payee(wrapper)).toBe('Bakery')
      expect(wrapper.get('[role="alert"]').text()).toBe('Broken.')
    })

    it('does not open the picker while a pick is being saved, which would lose its pick', async () => {
      server.reviewing = [3, 2]
      server.suggestions = [suggested]
      const { wrapper } = await open('/review')
      await settled()
      const press = async (text: string) => {
        const button = wrapper.findAll('article button').find((b) => b.text().includes(text))
        await button?.trigger('click')
      }
      await press('Groceries')
      await press('Other category')
      expect(document.querySelector('[role="dialog"]')).toBeNull()
      await flushPromises()
      expect(payee(wrapper)).toBe('Bakery')
      await press('Other category')
      await flushPromises()
      expect(document.querySelector('[role="dialog"]')).not.toBeNull()
    })

    type Wrapper = Awaited<ReturnType<typeof open>>['wrapper']
    const press = async (wrapper: Wrapper, text: string) => {
      const button = wrapper.findAll('main button').find((b) => b.text().startsWith(text))
      if (button === undefined) throw new Error(`no ${text} button`)
      await button.trigger('click')
      await flushPromises()
      await settled()
    }
    const done = (wrapper: Wrapper) => wrapper.get('[data-testid="review-progress"]').text()
    const status = (wrapper: Wrapper) => wrapper.get('main [role="status"]').text()

    it('skips to the back of the queue, past the first page, and forgets it on leaving', async () => {
      const third = { ...(server.transactions[1] ?? server.transactions[0]) } as Transaction
      server.transactions.push({ ...third, id: 9, payee: 'Cafe' })
      server.reviewing = [3, 2, 9]
      const { router, wrapper } = await open('/review')
      await settled()
      // A second press landing on the next card does nothing.
      await wrapper
        .findAll('article button')
        .find((b) => b.text() === 'Skip')
        ?.trigger('click')
      await flushPromises()
      await press(wrapper, 'Skip')
      expect(payee(wrapper)).toBe('Bakery')
      expect(status(wrapper)).toBe('Pet Shop: skipped')
      await press(wrapper, 'Skip')
      expect(payee(wrapper)).toBe('Cafe')
      await press(wrapper, 'Skip')
      expect(payee(wrapper)).toBe('Pet Shop')
      expect(done(wrapper)).toBe('0 of 3 done')
      // The last skip alone is taken back.
      await press(wrapper, 'Undo')
      expect(payee(wrapper)).toBe('Cafe')
      expect(
        wrapper
          .findAll('main button')
          .find((b) => b.text() === 'Undo')
          ?.attributes(),
      ).toHaveProperty('disabled')

      await router.push('/more')
      await router.push('/review')
      await flushPromises()
      expect(payee(wrapper)).toBe('Pet Shop')
    })

    it('can be left while the next page loads, and brings back the skipped when it fails', async () => {
      const bakery = server.transactions.find(({ id }) => id === 2)
      if (bakery === undefined) throw new Error('no Bakery')
      server.transactions.push({ ...bakery, id: 9, payee: 'Cafe' })
      server.reviewing = [3, 2, 9]
      let release: (response: Response) => void = () => undefined
      const page2 = (reply: () => Promise<Response>) => {
        vi.stubGlobal(
          'fetch',
          vi.fn((request: Request) => (request.url.includes('after=') ? reply() : answer(request))),
        )
      }
      page2(() => new Promise((resolve) => (release = resolve)))
      const { router, wrapper } = await open('/review')
      await settled()
      await press(wrapper, 'Skip')
      await press(wrapper, 'Skip')
      expect(wrapper.find('article').exists()).toBe(false)
      expect(wrapper.get('main').text()).not.toContain('Nothing to review.')
      await router.push('/more')
      // Looping on would hang here.
      release(Response.json({ items: [], next_cursor: null }))
      await flushPromises()
      expect(router.currentRoute.value.path).toBe('/more')

      // Two skipped, the third out of reach: they come back.
      page2(() => Promise.resolve(error(500, 'internal', 'Broken.')))
      const again = await open('/review')
      await settled()
      await press(again.wrapper, 'Skip')
      await press(again.wrapper, 'Skip')
      await vi.advanceTimersByTimeAsync(8000)
      await flushPromises()
      expect(payee(again.wrapper)).toBe('Pet Shop')
      expect(again.wrapper.get('[role="alert"]').text()).toBe('Broken.')
    })

    it('cannot skip to a next page that failed to load', async () => {
      server.reviewing = [2]
      vi.stubGlobal(
        'fetch',
        vi.fn(async (request: Request) => {
          const { pathname, search } = new URL(request.url)
          if (pathname !== '/api/v1/review') return answer(request)
          if (search !== '') return error(500, 'internal', 'Broken.')
          const page = (await (await answer(request)).json()) as object
          return Response.json({ ...page, next_cursor: 'x' })
        }),
      )
      const { wrapper } = await open('/review')
      await settled()
      const skip = () => wrapper.findAll('article button').find((b) => b.text() === 'Skip')
      expect(skip()?.attributes()).not.toHaveProperty('disabled')
      await press(wrapper, 'Skip')
      await vi.advanceTimersByTimeAsync(8000)
      await flushPromises()
      expect(payee(wrapper)).toBe('Bakery')
      expect(skip()?.attributes()).toHaveProperty('disabled')
    })

    it('shows a row again when its undo worked but the answer was lost', async () => {
      server.reviewing = [2]
      server.suggestions = [suggested]
      const { wrapper } = await open('/review')
      await settled()
      await press(wrapper, 'Groceries')
      server.reviewing = [2]
      vi.stubGlobal(
        'fetch',
        vi.fn((request: Request) =>
          request.method === 'POST' ? error(409, 'cant_undo', 'No.') : answer(request),
        ),
      )
      await press(wrapper, 'Undo')
      expect(payee(wrapper)).toBe('Bakery')
      expect(done(wrapper)).toBe('0 of 1 done')
    })

    it('cannot skip the only one', async () => {
      server.reviewing = [2]
      const { wrapper } = await open('/review')
      const skip = wrapper.findAll('article button').find((b) => b.text() === 'Skip')
      expect(skip?.attributes()).toHaveProperty('disabled')
    })

    it('undoes the last pick, even after the queue ran out', async () => {
      server.reviewing = [2]
      server.suggestions = [suggested]
      const { wrapper } = await open('/review')
      await settled()
      expect(done(wrapper)).toBe('0 of 1 done')
      await press(wrapper, 'Groceries')
      expect(wrapper.find('article').exists()).toBe(false)
      expect(done(wrapper)).toBe('1 of 1 done')
      expect(status(wrapper)).toBe('Bakery: Groceries')
      await press(wrapper, 'Undo')
      expect(payee(wrapper)).toBe('Bakery')
      expect(done(wrapper)).toBe('0 of 1 done')
      expect(server.decided).toEqual([])
    })

    it('makes a transfer with another account, which Undo takes back', async () => {
      server.reviewing = [3, 2]
      server.accounts = [
        fakeAccount(1, { name: 'Checking' }),
        fakeAccount(8, { name: 'Old card', closed: true }),
        fakeAccount(9, { name: 'Demo fund', balances_only: true }),
      ]
      const { wrapper } = await open('/review')
      await settled()
      await press(wrapper, 'Transfer')
      const sheet = document.querySelector('[role="dialog"]')
      const buttons = [...(sheet?.querySelectorAll<HTMLElement>('li button') ?? [])]
      // Not its own account, and closed ones last.
      expect(buttons.map((b) => b.textContent.trim())).toEqual(['Demo fund', 'Old cardClosed'])
      buttons[0]?.click()
      await flushPromises()
      expect(server.decided).toEqual([{ id: 3, account_id: 9 }])
      expect(payee(wrapper)).toBe('Bakery')
      expect(status(wrapper)).toBe('Pet Shop: Transfer to Demo fund')
      await press(wrapper, 'Undo')
      expect(payee(wrapper)).toBe('Pet Shop')
      expect(server.decided).toEqual([])
    })

    it('says why an undo failed, and offers it again unless it was refused', async () => {
      server.reviewing = [3, 2]
      server.suggestions = [suggested]
      const { wrapper } = await open('/review')
      await settled()
      await press(wrapper, 'Groceries')
      const failing = (status: number) => {
        vi.stubGlobal(
          'fetch',
          vi.fn((request: Request) =>
            request.method === 'POST'
              ? error(status, 'x', `No ${String(status)}.`)
              : answer(request),
          ),
        )
      }
      failing(500)
      await press(wrapper, 'Undo')
      expect(wrapper.get('main [role="alert"]').text()).toBe('No 500.')
      expect(status(wrapper)).toBe('Pet Shop: Groceries')
      failing(409)
      await press(wrapper, 'Undo')
      expect(wrapper.get('main [role="alert"]').text()).toBe('No 409.')
      expect(status(wrapper)).toBe('')
      expect(payee(wrapper)).toBe('Bakery')
    })

    it('ticks Always review and puts the old setting back when unticked', async () => {
      server.payees = [{ id: 1, name: 'Bakery', review_mode: 'never', look_alikes: [] }]
      server.reviewing = [2]
      const { wrapper } = await open('/review')
      const box = wrapper.get<HTMLInputElement>('article input[type="checkbox"]')
      expect(wrapper.get('article label').text()).toBe('Always review Bakery')
      expect(box.element.checked).toBe(false)
      await box.setValue(true)
      await flushPromises()
      expect(server.payees[0]?.review_mode).toBe('always')
      expect(box.element.checked).toBe(true)
      await box.setValue(false)
      await flushPromises()
      expect(server.payees[0]?.review_mode).toBe('never')
      expect(box.element.checked).toBe(false)
    })

    it('offers to merge a look-alike, asks first, and shows the row under the kept payee', async () => {
      server.payees = [
        { id: 1, name: 'Bakery', review_mode: 'auto', look_alikes: [4] },
        { id: 4, name: 'Bakery Ltd', review_mode: 'always', look_alikes: [] },
      ]
      server.reviewing = [2]
      const { wrapper } = await open('/review')
      expect(wrapper.get('article').text()).toContain('Same as Bakery Ltd?')
      await press(wrapper, 'Merge')
      await press(wrapper, 'Cancel')
      expect(server.payees).toHaveLength(2)
      await press(wrapper, 'Merge')
      await press(wrapper, 'Merge into Bakery Ltd')
      expect(payee(wrapper)).toBe('Bakery Ltd')
      expect(wrapper.get('main').text()).toContain(
        'Merged Bakery into Bakery Ltd: 1 transaction moved.',
      )
      expect(wrapper.get('article').text()).not.toContain('Same as')
    })
  })

  it('is listed under More and in the sidebar while rows wait, and not after', async () => {
    const { wrapper } = await open('/more')
    expect(labels(wrapper)).toEqual([
      'Spending',
      'Cash flow',
      'Transfers',
      'Categories',
      'Import from Actual',
      'Import a file',
      'From Actual, undecided',
      'Re-check history',
      'Categorizer accuracy',
      'Settings',
    ])
    expect(links(wrapper, 'Sidebar').map((a) => a.text())).toContain('From Actual, undecided')
    server.undecided = []
    const empty = await open('/more')
    expect(labels(empty.wrapper)).toEqual([
      'Spending',
      'Cash flow',
      'Transfers',
      'Categories',
      'Import from Actual',
      'Import a file',
      'Re-check history',
      'Categorizer accuracy',
      'Settings',
    ])
    expect(links(empty.wrapper, 'Sidebar').map((a) => a.text())).not.toContain(
      'From Actual, undecided',
    )
  })

  it('groups the rows by Actual category with count and total, and opens a group', async () => {
    const { wrapper } = await open('/undecided')
    expect(wrapper.get('h1').text()).toBe('From Actual, undecided')
    const groups = wrapper.findAll('main section')
    expect(groups.map((g) => g.get('h2').text())).toEqual(['Pets', 'Treats'])
    expect(groups[0]?.get('p').text()).toBe('2 rows · −€90.00')
    expect(groups[1]?.get('p').text()).toBe('1 row · −€5.00')
    expect(groups[0]?.findAll('li')).toHaveLength(0)
    await groups[0]?.get('button[aria-expanded]').trigger('click')
    await flushPromises()
    expect(
      wrapper
        .findAll('main section')[0]
        ?.findAll('li')
        .map((li) => li.text()),
    ).toEqual(['Pet ShopJan 5, 2026 · Checking−€20.00', 'VetJan 5, 2026 · Checking−€70.00'])
    expect(server.listedWith).toMatchObject({ undecided: 'true', actual_category: 'Pets' })
  })

  it('moves a whole group to a category, and the group leaves', async () => {
    const { wrapper } = await open('/undecided')
    const pets = wrapper.findAll('main section')[0]
    expect(pets?.get('button:not([aria-expanded])').attributes('disabled')).toBeDefined()
    const picker = pets?.get('select')
    // Hidden categories aren't offered.
    expect(picker?.findAll('option').map((o) => o.text())).toEqual(['Move all to…', 'Groceries'])
    await picker?.setValue('11')
    await pets?.get('button:not([aria-expanded])').trigger('click')
    await flushPromises()
    expect(server.decided).toEqual([{ actual_category: 'Pets', category_id: 11 }])
    expect(wrapper.findAll('main section').map((g) => g.get('h2').text())).toEqual(['Treats'])
  })

  it('sets one row from its detail, and it leaves the list', async () => {
    const { router, wrapper } = await open('/undecided')
    await wrapper.findAll('main section')[1]?.get('button[aria-expanded]').trigger('click')
    await flushPromises()
    await wrapper.get('main li a').trigger('click')
    await flushPromises()
    expect(router.currentRoute.value.fullPath).toBe('/undecided/2')
    const form = wrapper.get('aside form')
    await form.get('select').setValue('11')
    await form.trigger('submit')
    await flushPromises()
    expect(server.decided).toEqual([{ id: 2, category_id: 11 }])
    // Treats had only that row, so nothing is left in it.
    expect(wrapper.findAll('main section').map((g) => g.get('h2').text())).toEqual(['Pets'])
  })

  it('says nothing is left once the last group is decided', async () => {
    server.undecided = []
    const { wrapper } = await open('/undecided')
    expect(wrapper.get('main').text()).toContain('Nothing left to decide.')
  })

  it("offers the category in any row's detail, saving only a change", async () => {
    server.transactions = [
      { ...row(2, 'Bakery', -500), undecided: false, category_id: 12, category: 'Secret' },
    ]
    const { wrapper } = await open('/transactions/2')
    const form = wrapper.get('aside form')
    const save = () => form.get<HTMLButtonElement>('button[type=submit]').element
    // The hidden category it's in shows as picked, and isn't a change.
    expect(form.get<HTMLSelectElement>('select').element.value).toBe('12')
    expect(form.findAll('option').map((o) => o.text())).toContain('Secret (hidden)')
    expect(save().disabled).toBe(true)
    await form.get('select').setValue('11')
    expect(save().disabled).toBe(false)
    await form.trigger('submit')
    await flushPromises()
    expect(server.decided).toEqual([{ id: 2, category_id: 11 }])
    expect(wrapper.get('aside dl').text()).toContain('Set by Sam')
    expect(save().disabled).toBe(true)
  })

  it('offers no category on a split row or a transfer leg', async () => {
    server.transactions = [
      { ...row(3, 'Pet Shop', -2000), split: true },
      { ...row(2, 'Bakery', -500), transfer_account: 'Card', transfer_account_id: 2 },
    ]
    for (const path of ['/transactions/3', '/transactions/2']) {
      const { wrapper } = await open(path)
      expect(wrapper.find('aside dl').exists()).toBe(true)
      expect(wrapper.find('aside form select').exists()).toBe(false)
      expect(wrapper.find('aside input[name="change-payee"]').exists()).toBe(true)
    }
  })

  it('saves only the details that changed', async () => {
    server.transactions = [{ ...row(2, 'Bakery', -500), tags: ['trip'], memo: null }]
    const { wrapper } = await open('/transactions/2')
    const form = wrapper.get('aside form')
    const save = () => form.get<HTMLButtonElement>('button[type=submit]').element
    // The same tags typed another way aren't a change.
    await form.get('#change-tags').setValue('#trip')
    expect(save().disabled).toBe(true)
    await form.get('#change-payee').setValue(' Fake Bakery ')
    await form.get('#change-memo').setValue('buns')
    await form.get('#change-tags').setValue('trip, gift')
    await form.get('input[type="checkbox"]').setValue(true)
    await form.trigger('submit')
    await flushPromises()
    expect(server.edits).toEqual([
      { id: 2, payee: 'Fake Bakery', memo: 'buns', tags: ['trip', 'gift'], excluded: true },
    ])
    expect(server.decided).toEqual([])
    await vi.waitFor(() => {
      expect(save().disabled).toBe(true)
    })
  })

  it("shows the saved row's values after a save, whatever was typed", async () => {
    server.transactions = [{ ...row(2, 'Bakery', -500), memo: null }]
    const { wrapper } = await open('/transactions/2')
    const form = wrapper.get('aside form')
    await form.get('#change-payee').setValue('BAKERY')
    await form.trigger('submit')
    await flushPromises()
    expect(form.get<HTMLInputElement>('#change-payee').element.value).toBe('Bakery')
    expect(form.get<HTMLButtonElement>('button[type=submit]').element.disabled).toBe(true)
  })

  it('keeps what is typed while a save is on its way', async () => {
    server.transactions = [{ ...row(2, 'Bakery', -500), memo: null }]
    const { wrapper } = await open('/transactions/2')
    const form = wrapper.get('aside form')
    await form.get('#change-memo').setValue('buns')
    await form.trigger('submit')
    await form.get('#change-tags').setValue('gift')
    await flushPromises()
    expect(form.get<HTMLInputElement>('#change-tags').element.value).toBe('gift')
    expect(form.get<HTMLInputElement>('#change-memo').element.value).toBe('buns')
  })

  it("doesn't take a payee stored with spaces around it for a change", async () => {
    server.transactions = [{ ...row(2, ' Bakery ', -500), memo: null }]
    const { wrapper } = await open('/transactions/2')
    expect(wrapper.get<HTMLButtonElement>('aside form button[type=submit]').element.disabled).toBe(
      true,
    )
  })

  it('shows a refused tag beside the field', async () => {
    server.transactions = [{ ...row(2, 'Bakery', -500), memo: null }]
    const { wrapper } = await open('/transactions/2')
    await wrapper.get('#change-tags').setValue('no!')
    await wrapper.get('aside form').trigger('submit')
    await flushPromises()
    expect(wrapper.get('#change-tags-error').text()).toBe('Use letters, digits, - and _ in a tag.')
  })

  it('says why a category was refused', async () => {
    server.transactions = [row(2, 'Bakery', -500)]
    const { wrapper } = await open('/transactions/2')
    server.transactions = []
    await wrapper.get('aside select').setValue('11')
    await wrapper.get('aside form').trigger('submit')
    await flushPromises()
    expect(wrapper.get('aside [role=alert]').text()).not.toBe('')
  })
})
