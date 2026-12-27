// The history re-check in words (docs/spec/m3-categorization-review.md#history-re-check).
import type { RecheckPayee, SlipDecision } from '@/api/historyRecheck'
import { countTransactions } from './ruleForm'

/**
 * "2 are labelled otherwise." When some of those were kept, or are a recent switch, also how many
 * are left to check, so the numbers add up *(agent)*.
 */
export function otherwiseWords(payee: RecheckPayee): string {
  const others = payee.categorized_rows - payee.usual_rows
  const words = `${String(others)} ${others === 1 ? 'is' : 'are'} labelled otherwise`
  const { length } = payee.flagged
  return length === others ? `${words}.` : `${words}, ${String(length)} to check.`
}

/** What a decision did: "Demo Station: 2 transactions fixed to Gas." */
export function decidedWords(
  decision: SlipDecision,
  payee: string,
  count: number,
  usual: string,
): string {
  const rows = countTransactions(count)
  return decision === 'fix'
    ? `${payee}: ${rows} fixed to ${usual}.`
    : `${payee}: ${rows} kept as ${count === 1 ? 'it is' : 'they are'}.`
}
