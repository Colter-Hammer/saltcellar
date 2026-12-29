// The app with made-up data in it, for trying a change by hand and taking its screenshots:
// `just demo` keeps it up until it's stopped, `just demo <script>` runs a script against it.
// It runs the built server on a free port with a throwaway data dir, which goes when it ends.
//
// The script is a .ts or .mjs file anywhere (/tmp, say) whose default export takes a `Demo`:
//
//   export default async ({ desktop, phone, seed, shot }) => {
//     await desktop.goto('/budget')
//     await shot(desktop, 'empty')
//     await seed()
//     await phone.goto('/budget')
//     await phone.getByRole('meter').first().waitFor()
//     await shot(phone, 'phone')
//   }
import { execFileSync, spawn } from 'node:child_process'
import { mkdirSync, mkdtempSync, rmSync } from 'node:fs'
import { createServer } from 'node:net'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { pathToFileURL } from 'node:url'
import { chromium, devices, type BrowserContextOptions, type Page } from '@playwright/test'
import { setupCode } from '../e2e/app.ts'
import { PASSWORD, USERNAME } from '../e2e/login-state.ts'
import { importRows } from '../e2e/review-rows.ts'

const ROOT = resolve(import.meta.dirname, '../..')
const DESKTOP = { viewport: { width: 1280, height: 900 } }

interface Demo {
  /** Logged-in pages. A script that wants another (dark, a short window) calls `open`. */
  desktop: Page
  phone: Page
  open: (options: BrowserContextOptions) => Promise<Page>
  /** Fills the app with `seed`'s data. Not done beforehand, so a script can see the empty app. */
  seed: () => Promise<Seeded>
  /** Calls `/api/v1/<path>` and returns its JSON; throws when it's refused. */
  api: Api
  /** Saves a full-page screenshot as `<name>.png` in the branch's folder and prints its path. */
  shot: (page: Page, name: string) => Promise<void>
}

type Api = <T = { id: number }>(method: string, path: string, data?: object) => Promise<T>

interface Seeded {
  /** `YYYY-MM`, `count` months before this one. */
  monthsAgo: (count: number) => string
  account: number
  groups: Record<'food' | 'home' | 'fun', number>
  categories: Record<'groceries' | 'dining' | 'rent' | 'utilities' | 'games', number>
}

/**
 * Three months of made-up spending on one account: budgets that are over, near and under, one over
 * three months, a split, an excluded row, a refund and two uncategorized rows waiting in Review.
 */
async function seed(api: Api, page: Page): Promise<Seeded> {
  const today = new Date()
  const day = (monthsBack: number, dayOfMonth: number) =>
    new Date(
      Date.UTC(
        today.getUTCFullYear(),
        today.getUTCMonth() - monthsBack,
        monthsBack === 0 ? Math.min(dayOfMonth, today.getUTCDate()) : dayOfMonth,
      ),
    )
      .toISOString()
      .slice(0, 10)
  const monthsAgo = (count: number) => day(count, 1).slice(0, 7)

  const group = async (name: string) =>
    (await api('POST', 'category-groups', { name, kind: 'expense' })).id
  const category = async (group_id: number, name: string) =>
    (await api('POST', 'categories', { group_id, name })).id
  const groups = { food: await group('Food'), home: await group('Home'), fun: await group('Fun') }
  const categories = {
    groceries: await category(groups.food, 'Groceries'),
    dining: await category(groups.food, 'Dining out'),
    rent: await category(groups.home, 'Rent'),
    utilities: await category(groups.home, 'Utilities'),
    games: await category(groups.fun, 'Games'),
  }

  const budget = (of: object, target_minor: number, period_months = 1) =>
    api('POST', 'budgets', {
      ...of,
      target_minor,
      period_months,
      start_month: monthsAgo(2),
      repeats: true,
    })
  await budget({ group_id: groups.food }, 60000)
  await budget({ category_id: categories.groceries }, 45000)
  await budget({ category_id: categories.dining }, 10000)
  await budget({ category_id: categories.rent }, 130000)
  await budget({ category_id: categories.utilities }, 30000, 3)

  const { id: account } = await api('POST', 'accounts', {
    name: 'Demo checking',
    type: 'checking',
    role: 'budgeted',
    balance_minor: 500000,
  })
  const row = (date: string, amount_minor: number, category_id: number, payee: string) =>
    api('POST', 'transactions', { account_id: account, date, amount_minor, category_id, payee })
  for (const month of [0, 1, 2]) {
    await row(day(month, 1), -120000, categories.rent, 'Demo Landlord')
    await row(day(month, 3), -41000 - month * 1500, categories.groceries, 'Demo Grocer')
    await row(day(month, 5), -12500 + month * 3000, categories.dining, 'Demo Diner')
    await row(day(month, 8), -8200, categories.utilities, 'Demo Power')
  }
  await row(day(0, 9), -2500, categories.games, 'Demo Arcade')
  await row(day(0, 10), 900, categories.groceries, 'Demo Grocer refund')
  const split = await row(day(0, 11), -9000, categories.groceries, 'Demo Superstore')
  await api('PUT', `transactions/${String(split.id)}/splits`, {
    lines: [
      { category_id: categories.groceries, amount_minor: -6000 },
      { category_id: categories.games, amount_minor: -3000 },
    ],
  })
  const excluded = await row(day(0, 12), -7700, categories.dining, 'Demo Work Lunch')
  await api('PUT', `transactions/${String(excluded.id)}/excluded`, { excluded: true })
  await importRows(page, 'Demo checking', [
    `${day(0, 13)},DEMO MYSTERY SHOP,-23.45`,
    `${day(0, 14)},DEMO UNKNOWN CAFE,-6.10`,
  ])
  return { monthsAgo, account, groups, categories }
}

/** Where the branch's screenshots go: the main checkout's .scratch/, which outlives a worktree. */
function shotsDir(): string {
  const git = (...args: string[]) => execFileSync('git', args, { cwd: ROOT, encoding: 'utf8' })
  const main = /^worktree (.+)$/m.exec(git('worktree', 'list', '--porcelain'))?.[1] ?? ROOT
  const branch = git('branch', '--show-current').trim() || 'detached'
  return join(main, '.scratch/screenshots', branch.replaceAll('/', '-'))
}

function freePort(): Promise<number> {
  return new Promise((done, failed) => {
    const server = createServer()
    server.once('error', failed)
    server.listen(0, '127.0.0.1', () => {
      const address = server.address()
      server.close(() => {
        if (address !== null && typeof address === 'object') done(address.port)
        else failed(new Error('no free port'))
      })
    })
  })
}

/** Starts the built server; resolves with its log once the setup code is in it. */
function startServer(dataDir: string, port: number) {
  const server = spawn(join(ROOT, 'target/debug/budget'), {
    cwd: ROOT, // it serves web/dist from there
    env: { ...process.env, BUDGET_DATA_DIR: dataDir, BUDGET_LISTEN: `127.0.0.1:${String(port)}` },
  })
  let log = ''
  const code = new Promise<string>((done, failed) => {
    const read = (chunk: Buffer) => {
      log += chunk.toString()
      if (/Setup code: \S+\s/.test(log)) done(setupCode(log))
    }
    server.stdout.on('data', read)
    server.stderr.on('data', read)
    server.once('error', failed)
    server.once('exit', () => {
      failed(new Error(`the server ended:\n${log}`))
    })
  })
  return { server, code }
}

async function main(script: string | undefined) {
  const dataDir = mkdtempSync(join(tmpdir(), 'saltcellar-demo-'))
  const port = await freePort()
  const base = `http://127.0.0.1:${String(port)}`
  const { server, code } = startServer(dataDir, port)
  const stopped = new Promise<void>((done) => {
    for (const signal of ['SIGINT', 'SIGTERM', 'SIGHUP'] as const) {
      process.once(signal, () => {
        done()
      })
    }
  })
  const browser = await chromium.launch({ handleSIGINT: false, handleSIGTERM: false })
  try {
    const first = await browser.newContext({ ...DESKTOP, baseURL: base, locale: 'en-US' })
    const api: Api = async <T>(method: string, path: string, data?: object) => {
      const response = await first.request.fetch(`/api/v1/${path}`, {
        method,
        headers: { 'Content-Type': 'application/json' },
        ...(data && { data }),
      })
      const body = await response.text()
      if (!response.ok()) throw new Error(`${method} ${path}: ${String(response.status())} ${body}`)
      return (body === '' ? undefined : JSON.parse(body)) as T
    }
    await api('POST', 'setup', {
      code: await code,
      currency: 'USD',
      timezone: 'UTC',
      display_name: 'Sam Example',
      username: USERNAME,
      password: PASSWORD,
      password_again: PASSWORD,
    })
    const storageState = await first.storageState()
    const errors: string[] = []
    const open = async (options: BrowserContextOptions) => {
      const context = await browser.newContext({
        baseURL: base,
        locale: 'en-US',
        storageState,
        ...options,
      })
      const page = await context.newPage()
      page.on('pageerror', (error) => errors.push(error.message))
      page.on('console', (message) => {
        if (message.type() === 'error') errors.push(message.text())
      })
      return page
    }
    const fill = async () => {
      const page = await open(DESKTOP)
      const seeded = await seed(api, page)
      await page.context().close()
      return seeded
    }

    if (script === undefined) {
      await fill()
      console.log(`${base}  (user ${USERNAME}, password "${PASSWORD}"; stop it with Ctrl-C)`)
      await stopped
      return
    }

    const dir = shotsDir()
    const shot = async (page: Page, name: string) => {
      const path = join(dir, `${name}.png`)
      mkdirSync(dir, { recursive: true })
      await page.waitForLoadState('networkidle')
      await page.screenshot({ path, fullPage: true })
      console.log(path)
    }
    const { default: run } = (await import(pathToFileURL(resolve(script)).href)) as {
      default: (demo: Demo) => Promise<void>
    }
    const pages = { desktop: await open(DESKTOP), phone: await open(devices['Pixel 7']) }
    const interrupted = stopped.then(() => {
      throw new Error('stopped')
    })
    await Promise.race([run({ ...pages, open, seed: fill, api, shot }), interrupted])
    for (const error of errors) console.log(`browser error: ${error}`)
  } finally {
    await browser.close()
    const ended = new Promise((done) => server.once('exit', done))
    if (server.exitCode === null && server.kill()) await ended
    rmSync(dataDir, { recursive: true, force: true })
  }
}

await main(process.argv[2])
