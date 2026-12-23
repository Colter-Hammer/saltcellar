// Sync flags on rows (docs/spec/m2-bank-data.md#sync-health-in-the-ui): the badge's words.
import type { TransactionRow } from '@/api/transactions'

type SyncFlag = NonNullable<TransactionRow['sync_flag']>

const BADGES: Record<SyncFlag, string> = {
  possible_duplicate: 'Duplicate?',
  possible_manual_match: 'Manual match?',
  not_seen_at_bank: 'Not at bank',
  amount_changed_split: 'Fix split',
}

/** The flag's badge in the list and the detail, like "Duplicate?" *(agent)*. */
export function flagBadge(flag: SyncFlag): string {
  return BADGES[flag]
}
