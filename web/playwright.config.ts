// End-to-end tests (docs/standards.md#tests), run against the app image: `just e2e` starts it with
// compose, CI with `docker run`. Both pass its address in E2E_BASE_URL, a command that prints its
// log in E2E_APP_LOGS, where the setup test finds the setup code, and a command that runs `budget`
// in it in E2E_APP_EXEC, for the reset link. The milestone smoke tests in e2e/smoke/ claim a fresh
// install of their own, at E2E_SMOKE_BASE_URL with its log in E2E_SMOKE_APP_LOGS, so they run
// beside the rest without sharing its state; milestone 2's does the same at E2E_M2_BASE_URL (log in
// E2E_M2_APP_LOGS) against a fake Bridge of its own at E2E_M2_BRIDGE_URL; milestone 3's at
// E2E_M3_BASE_URL (log in E2E_M3_APP_LOGS). Beside the main install runs a fake SimpleFIN Bridge
// it can claim, whose setup tokens the tests mint at E2E_BRIDGE_URL.
import { defineConfig, devices } from '@playwright/test'
import { STORAGE_STATE } from './e2e/login-state.js'

export default defineConfig({
  testDir: 'e2e',
  forbidOnly: !!process.env.CI,
  // No retries: the setup test claims the install once, so a retry would find it claimed.
  retries: 0,
  reporter: process.env.CI ? [['list'], ['html', { open: 'never' }]] : 'list',
  use: {
    baseURL: process.env.E2E_BASE_URL ?? 'http://localhost:8080',
    trace: 'retain-on-failure',
  },
  projects: [
    // Each milestone's main flow, from the setup wizard on, on an install of its own.
    {
      name: 'smoke',
      testMatch: 'smoke/m1.spec.ts',
      use: {
        ...devices['Desktop Chrome'],
        baseURL: process.env.E2E_SMOKE_BASE_URL ?? 'http://localhost:8081',
      },
    },
    // Milestone 2's, on a third install: it has a secret key and its own fake Bridge.
    {
      name: 'smoke-m2',
      testMatch: 'smoke/m2.spec.ts',
      use: {
        ...devices['Desktop Chrome'],
        baseURL: process.env.E2E_M2_BASE_URL ?? 'http://localhost:8183',
      },
    },
    // Milestone 3's, on a fourth.
    {
      name: 'smoke-m3',
      testMatch: 'smoke/m3.spec.ts',
      use: {
        ...devices['Desktop Chrome'],
        baseURL: process.env.E2E_M3_BASE_URL ?? 'http://localhost:8185',
      },
    },
    // The fresh install is claimed first, through the setup wizard, on a phone.
    { name: 'setup', testMatch: 'setup.spec.ts', use: { ...devices['Pixel 7'] } },
    // Then the reset link and the profile, on their own: they end sessions, the shared one among
    // them, and leave a new one in STORAGE_STATE.
    {
      name: 'profile',
      testMatch: 'profile.spec.ts',
      dependencies: ['setup'],
      use: { ...devices['Desktop Chrome'], storageState: STORAGE_STATE },
    },
    // Then the categories, on their own too: the list is the install's, and the test works it on
    // both widths in turn.
    {
      name: 'categories',
      testMatch: 'categories.spec.ts',
      dependencies: ['profile'],
      use: { ...devices['Desktop Chrome'], storageState: STORAGE_STATE },
    },
    // Then the two layouts: a phone (tab bar) and a desktop (sidebar), both in Chromium.
    {
      name: 'phone',
      testIgnore: [
        'setup.spec.ts',
        'profile.spec.ts',
        'categories.spec.ts',
        'import-commit.spec.ts',
        'accounts.spec.ts',
        'accounts-edit.spec.ts',
        'transactions.spec.ts',
        'undecided.spec.ts',
        'imports.spec.ts',
        'manual-accounts.spec.ts',
        'new-accounts.spec.ts',
        'manual-entry.spec.ts',
        'manual-adoption.spec.ts',
        'sync-flags.spec.ts',
        'sync-errors.spec.ts',
        'sync-health.spec.ts',
        'csv-import.spec.ts',
        'ofx-import.spec.ts',
        'import-overlap.spec.ts',
        'payee-merge.spec.ts',
        'transaction-edit.spec.ts',
        'split-sheet.spec.ts',
        'auto-categorized.spec.ts',
        'review.spec.ts',
        'review-controls.spec.ts',
        'transfers.spec.ts',
        'rule-editor.spec.ts',
        'rule-suggestions.spec.ts',
        'history-recheck.spec.ts',
        'budgets.spec.ts',
        'budget-screen.spec.ts',
        'spending-report.spec.ts',
        'cash-flow-report.spec.ts',
        'smoke/**',
      ],
      dependencies: ['categories'],
      use: { ...devices['Pixel 7'], storageState: STORAGE_STATE },
    },
    {
      name: 'desktop',
      testIgnore: [
        'setup.spec.ts',
        'profile.spec.ts',
        'categories.spec.ts',
        'import-commit.spec.ts',
        'accounts.spec.ts',
        'accounts-edit.spec.ts',
        'transactions.spec.ts',
        'undecided.spec.ts',
        'imports.spec.ts',
        'manual-accounts.spec.ts',
        'new-accounts.spec.ts',
        'manual-entry.spec.ts',
        'manual-adoption.spec.ts',
        'sync-flags.spec.ts',
        'sync-errors.spec.ts',
        'sync-health.spec.ts',
        'csv-import.spec.ts',
        'ofx-import.spec.ts',
        'import-overlap.spec.ts',
        'payee-merge.spec.ts',
        'transaction-edit.spec.ts',
        'split-sheet.spec.ts',
        'auto-categorized.spec.ts',
        'review.spec.ts',
        'review-controls.spec.ts',
        'transfers.spec.ts',
        'rule-editor.spec.ts',
        'rule-suggestions.spec.ts',
        'history-recheck.spec.ts',
        'budgets.spec.ts',
        'budget-screen.spec.ts',
        'spending-report.spec.ts',
        'cash-flow-report.spec.ts',
        'smoke/**',
      ],
      dependencies: ['categories'],
      use: { ...devices['Desktop Chrome'], storageState: STORAGE_STATE },
    },
    // Last, the import itself, once: while it's in place every other upload is refused, and the
    // install has accounts.
    {
      name: 'import-commit',
      testMatch: 'import-commit.spec.ts',
      dependencies: ['phone', 'desktop'],
      use: { ...devices['Desktop Chrome'], storageState: STORAGE_STATE },
    },
    // Then Accounts, with the imported accounts in it: the test works both widths in turn.
    {
      name: 'accounts',
      testMatch: 'accounts.spec.ts',
      dependencies: ['import-commit'],
      use: { ...devices['Desktop Chrome'], storageState: STORAGE_STATE },
    },
    // And Transactions, with the imported rows in it, on both widths in turn.
    {
      name: 'transactions',
      testMatch: 'transactions.spec.ts',
      dependencies: ['import-commit'],
      use: { ...devices['Desktop Chrome'], storageState: STORAGE_STATE },
    },
    // Then editing an imported account, once the specs above have read the accounts as imported.
    {
      name: 'accounts-edit',
      testMatch: 'accounts-edit.spec.ts',
      dependencies: ['accounts', 'transactions'],
      use: { ...devices['Desktop Chrome'], storageState: STORAGE_STATE },
    },
    // Last, From Actual, undecided: it sets categories on the imported rows, which the specs above
    // read.
    {
      name: 'undecided',
      testMatch: 'undecided.spec.ts',
      dependencies: ['accounts-edit'],
      use: { ...devices['Desktop Chrome'], storageState: STORAGE_STATE },
    },
    // Then Settings › Imports: it undoes the import and imports again.
    {
      name: 'imports',
      testMatch: 'imports.spec.ts',
      dependencies: ['undecided'],
      use: { ...devices['Desktop Chrome'], storageState: STORAGE_STATE },
    },
    // Then a manual account, created and given a new balance, after every spec that reads the
    // accounts.
    {
      name: 'manual-accounts',
      testMatch: 'manual-accounts.spec.ts',
      dependencies: ['imports'],
      use: { ...devices['Desktop Chrome'], storageState: STORAGE_STATE },
    },
    // Then the bank connection: claiming the fake Bridge brings new accounts to Accounts.
    {
      name: 'new-accounts',
      testMatch: 'new-accounts.spec.ts',
      dependencies: ['manual-accounts'],
      use: { ...devices['Desktop Chrome'], storageState: STORAGE_STATE },
    },
    // Then manual entry, on the manual account above and the imported categories: it works a
    // phone and a desktop in turn.
    {
      name: 'manual-entry',
      testMatch: 'manual-entry.spec.ts',
      dependencies: ['new-accounts'],
      use: { ...devices['Desktop Chrome'], storageState: STORAGE_STATE },
    },
    // Then a manual row on the tracked checking account, which a sync adopts: it switches the
    // fake Bridge's scenario, so nothing runs beside it.
    {
      name: 'manual-adoption',
      testMatch: 'manual-adoption.spec.ts',
      dependencies: ['manual-entry'],
      use: { ...devices['Desktop Chrome'], storageState: STORAGE_STATE },
    },
    // Then sync flags and Recently dropped by bank, on the same account: it switches the fake
    // Bridge's scenario too.
    {
      name: 'sync-flags',
      testMatch: 'sync-flags.spec.ts',
      dependencies: ['manual-adoption'],
      use: { ...devices['Desktop Chrome'], storageState: STORAGE_STATE },
    },
    // Last, errors and a paused connection: they switch the fake Bridge's scenario and pause the
    // connection until a new setup token, so nothing runs beside them.
    {
      name: 'sync-errors',
      testMatch: 'sync-errors.spec.ts',
      dependencies: ['sync-flags'],
      use: { ...devices['Desktop Chrome'], storageState: STORAGE_STATE },
    },
    // After the errors: the sync status spot and sheet, on a broken bank link.
    {
      name: 'sync-health',
      testMatch: 'sync-health.spec.ts',
      dependencies: ['sync-errors'],
      use: { ...devices['Desktop Chrome'], storageState: STORAGE_STATE },
    },
    // Last, the CSV import, on an account of its own.
    {
      name: 'csv-import',
      testMatch: 'csv-import.spec.ts',
      dependencies: ['sync-health'],
      use: { ...devices['Desktop Chrome'], storageState: STORAGE_STATE },
    },
    // Then the OFX import, on accounts of its own, after the CSV import's batches are undone.
    {
      name: 'ofx-import',
      testMatch: 'ofx-import.spec.ts',
      dependencies: ['csv-import'],
      use: { ...devices['Desktop Chrome'], storageState: STORAGE_STATE },
    },
    // Then an Actual export over the synced checking account: a sync, then the import.
    {
      name: 'import-overlap',
      testMatch: 'import-overlap.spec.ts',
      dependencies: ['ofx-import'],
      use: { ...devices['Desktop Chrome'], storageState: STORAGE_STATE },
    },
    // Then merging two payees, on rows and an account of its own.
    {
      name: 'payee-merge',
      testMatch: 'payee-merge.spec.ts',
      dependencies: ['import-overlap'],
      use: { ...devices['Desktop Chrome'], storageState: STORAGE_STATE },
    },
    // Then editing a transaction's details, on rows of its own.
    {
      name: 'transaction-edit',
      testMatch: 'transaction-edit.spec.ts',
      dependencies: ['payee-merge'],
      use: { ...devices['Desktop Chrome'], storageState: STORAGE_STATE },
    },
    // Then rows categorized by payee history, on an account of its own.
    {
      name: 'auto-categorized',
      testMatch: 'auto-categorized.spec.ts',
      dependencies: ['split-sheet'],
      use: { ...devices['Desktop Chrome'], storageState: STORAGE_STATE },
    },
    // Then the Review inbox and its badge, on an account of its own.
    {
      name: 'review',
      testMatch: 'review.spec.ts',
      dependencies: ['auto-categorized'],
      use: { ...devices['Desktop Chrome'], storageState: STORAGE_STATE },
    },
    // Then splitting transactions, on rows of its own, on both widths in turn.
    {
      name: 'split-sheet',
      testMatch: 'split-sheet.spec.ts',
      dependencies: ['transaction-edit'],
      use: { ...devices['Desktop Chrome'], storageState: STORAGE_STATE },
    },
    // Then Review's controls, on rows and an account of its own.
    {
      name: 'review-controls',
      testMatch: 'review-controls.spec.ts',
      dependencies: ['review'],
      use: { ...devices['Desktop Chrome'], storageState: STORAGE_STATE },
    },
    // Then the Transfers screen, on accounts of its own.
    {
      name: 'transfers',
      testMatch: 'transfers.spec.ts',
      dependencies: ['review-controls'],
      use: { ...devices['Desktop Chrome'], storageState: STORAGE_STATE },
    },
    // Then adding a rule and applying it to past rows, on an account of its own.
    {
      name: 'rule-editor',
      testMatch: 'rule-editor.spec.ts',
      dependencies: ['transfers'],
      use: { ...devices['Desktop Chrome'], storageState: STORAGE_STATE },
    },
    // Then the rules corrections suggest, on accounts of its own.
    {
      name: 'rule-suggestions',
      testMatch: 'rule-suggestions.spec.ts',
      dependencies: ['rule-editor'],
      use: { ...devices['Desktop Chrome'], storageState: STORAGE_STATE },
    },
    // Then the history re-check, on an account of its own.
    {
      name: 'history-recheck',
      testMatch: 'history-recheck.spec.ts',
      dependencies: ['rule-suggestions'],
      use: { ...devices['Desktop Chrome'], storageState: STORAGE_STATE },
    },
    // Then Settings › Budgets, on a desktop and a phone in turn.
    {
      name: 'budgets',
      testMatch: 'budgets.spec.ts',
      dependencies: ['history-recheck'],
      use: { ...devices['Desktop Chrome'], storageState: STORAGE_STATE },
    },
    // Then the Budget screen, over the budgets left there, on a desktop and a phone in turn.
    {
      name: 'budget-screen',
      testMatch: 'budget-screen.spec.ts',
      dependencies: ['budgets'],
      use: { ...devices['Desktop Chrome'], storageState: STORAGE_STATE },
    },
    // Then the Spending report, on groups and rows of its own, on a desktop and a phone in turn.
    {
      name: 'spending-report',
      testMatch: 'spending-report.spec.ts',
      dependencies: ['budget-screen'],
      use: { ...devices['Desktop Chrome'], storageState: STORAGE_STATE },
    },
    // Then Cash flow, on rows and an account of its own, on a desktop and a phone in turn.
    {
      name: 'cash-flow-report',
      testMatch: 'cash-flow-report.spec.ts',
      dependencies: ['spending-report'],
      use: { ...devices['Desktop Chrome'], storageState: STORAGE_STATE },
    },
  ],
})
