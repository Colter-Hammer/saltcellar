// Navigation grows with the milestones: only screens that exist are listed (docs/spec/foundations.md#frontend).
import {
  ArrowLeftRight,
  ArrowDownToLine,
  ChartColumn,
  ChartLine,
  ChartPie,
  FileUp,
  FolderTree,
  History,
  Inbox,
  Landmark,
  List,
  ListChecks,
  Menu,
  Settings,
  Wallet,
} from '@lucide/vue'
import type { Component } from 'vue'

export type Tab = 'transactions' | 'review' | 'budget' | 'accounts' | 'more'

export interface NavItem {
  to: string
  label: string
  icon: Component
}

/** The phone tab bar. */
export const tabs: readonly (NavItem & { tab: Tab })[] = [
  { tab: 'transactions', to: '/transactions', label: 'Transactions', icon: List },
  { tab: 'review', to: '/review', label: 'Review', icon: Inbox },
  { tab: 'budget', to: '/budget', label: 'Budget', icon: Wallet },
  { tab: 'accounts', to: '/accounts', label: 'Accounts', icon: Landmark },
  { tab: 'more', to: '/more', label: 'More', icon: Menu },
]

/** The reports, under their own heading in the sidebar and in More. */
export const reportItems: readonly NavItem[] = [
  { to: '/reports/spending', label: 'Spending', icon: ChartPie },
  { to: '/reports/cash-flow', label: 'Cash flow', icon: ChartColumn },
]

/** What More lists on phones below the reports; the desktop sidebar shows them directly. */
export function moreItems(undecided: boolean): readonly NavItem[] {
  return [
    { to: '/transfers', label: 'Transfers', icon: ArrowLeftRight },
    { to: '/categories', label: 'Categories', icon: FolderTree },
    { to: '/import', label: 'Import from Actual', icon: ArrowDownToLine },
    { to: '/import/file', label: 'Import a file', icon: FileUp },
    // Only while some imported rows still wait for a category.
    ...(undecided ? [{ to: '/undecided', label: 'From Actual, undecided', icon: ListChecks }] : []),
    { to: '/history-recheck', label: 'Re-check history', icon: History },
    { to: '/categorizer-accuracy', label: 'Categorizer accuracy', icon: ChartLine },
    { to: '/settings', label: 'Settings', icon: Settings },
  ]
}

/** The sidebar's sections, in order; the reports' has a heading. */
export function sidebarSections(undecided: boolean) {
  return [
    { heading: undefined, items: tabs.filter(({ tab }) => tab !== 'more') },
    { heading: 'Reports', items: reportItems },
    { heading: undefined, items: moreItems(undecided) },
  ]
}
