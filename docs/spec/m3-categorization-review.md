# Milestone 3: Categorization + Review

**Goal:** categorizing is the biggest chore the app removes. Most transactions categorize themselves with very high precision; the rest wait in a Review inbox that is fast to work through, one transaction at a time; corrections teach the app.

**Done when:** new transactions from sync and file import go through the pipeline; the Review inbox, splits, the Transfers screen, Rules & payees, History re-check and the accuracy page work in the browser; the Playwright smoke test covers reviewing, splitting and confirming a transfer on fake data.

Measured on the owner's real history (a replay where each row was predicted only from earlier days), payee history alone auto-applied about 83% of rows at about 98% precision. That is the bar: auto-apply only what is that reliable; everything else goes to Review with good suggestions.

## The pipeline

Runs for each new transaction from bank sync and file import, and once over rows left uncategorized by the Actual import. Manual entry only gets suggestions (a manual row needs a category at entry). Pending rows are categorized right away; a pending row keeps its category when it posts.

1. **Normalize** the bank text to a payee.
2. **Transfer detection.** Matched legs skip every later step.
3. **Payee review setting.**
4. **Rules.**
5. **Payee history vote.**
6. **Classifier** (suggestions only).
7. **Decide:** a rule or history result auto-applies; anything else goes to Review with suggestions and a reason.

### 1. Normalize

Fold the bank's text into a payee spelling: strip processor prefixes (`SQ *`, `TST*`, `PAYPAL *` and similar), store numbers, city/state, long digit runs and ids; collapse case and punctuation; title-case. A trailing `CO` is kept as a business suffix, not read as Colorado *(agent)*. The bank feed often already supplies a cleaned payee name; when it does, normalize that and keep the raw description as a rule and classifier input.

- A known spelling (a `payee_aliases` hit) → its payee.
- An unknown spelling → a new payee is created automatically.
- A look-alike of an existing payee (same leading word(s) after normalization, or a small edit distance *(agent)*) → the review card shows "Same as <payee>? Merge". Never merged automatically. Merging repoints the aliases, so the spelling becomes an alias of the kept payee.
- New rows from sync and file imports get their payee from one `db` call, `payee_for_new_row`, then run the rest of the pipeline (`db`'s `pipeline`, whose step list is where later steps join). A payee it creates gets its look-alikes recorded in `payee_look_alikes` (payee, look-alike) for the merge prompt *(agent)*; a payee of exactly the same name that already exists is reused, never replaced.
- Spellings that should land on the starter always-review payees (numbered checks → Check, ATM and teller withdrawals → Cash Withdrawal, and the listed merchants' common bank spellings) are built-in normalizer patterns *(agent)*.

### 2. Transfer detection

Equal and opposite amounts between two of the household's own accounts, close in time. **Strong** pairs (plus transfer-like text, such as the other account's last four digits) match automatically. **Weak** pairs become **Transfer candidates** on the Transfers screen, not in Review; until decided, neither leg counts as spending or waits for review. Matched legs carry no category.

Rows the Actual import marked as Transfer count as transfer-like text. A Transfer-marked row with no opposite leg becomes a Transfer candidate with two choices: **Pick a category** (a payment to a card the app doesn't track is spending) or **Transfer to <balances-only account>** (one-legged). Never automatic. Like any candidate it neither counts as spending nor waits in Review until decided.

- **Candidates:** exactly equal and opposite amounts between two of the household's accounts, at most **5 days** apart, either leg first (card issuers often post the payment credit a day before the checking debit). The same rule for every account pair. Synced, imported and manual rows can all be legs.
- **Strong → matched automatically:** the only candidate on both sides within the window, and at least one leg looks like a transfer: it names the other account's last four digits, or a transfer phrase ("Payment Thank You", "Funds Transfer", "Pmt", "Transfer"; the list lives in `domain` *(agent)*), or it was marked Transfer by the Actual import. A description naming the last four digits of some *other* account rules the pair out (two same-day transfers of the same amount to different accounts). Recorded as `matched_by = 'auto'`, `state = 'confirmed'`.
- **Weak → Transfer candidate:** amounts match but there are several candidates or no transfer-like text. Shown on the Transfers screen (`state = 'suggested'`); both legs stay out of Review and the Uncategorized line until decided, with no expiry. Rejecting deletes the pair and sends each leg through the rest of the pipeline. A manual row only ever forms a Transfer candidate, never an automatic pair.
- **Pending legs** pair at once; the pair carries over when the row posts and goes when the pending row vanishes.
- **Lone legs:** a transfer-like row with no partner yet waits out of Review for up to 5 days (`awaiting_transfer_until`), counted as Uncategorized meanwhile, then goes on through the pipeline. Meanwhile it's under **Lone legs** on the Transfers screen.
- **One-legged transfers** (into a balances-only account): matched only by a **mark as transfer to account X** rule, never guessed. The first time a description names a balances-only account (its last four digits or its institution's name), the app suggests that rule (`one_legged_transfer`).
- *(agent)* The rules are `domain::transfers`. Its finer points:
  - **Last four digits** count only as exactly four digits ending a word ("0022", "xxxx0022"), not as the end of a longer (reference) number or the year of a full date. A leg may name its own account. Digits that two accounts share neither prove a pair nor rule it out.
  - **Phrases** match as whole words, whatever the case and punctuation. Bare "autopay" and "card payment" aren't on the list: bills and purchases say them too.
  - **Several candidates:** a ruled-out pair isn't a candidate. A row is in at most one Transfer candidate (one `transfers` row), picked by a named account first, then transfer-like text, then the closest dates, then the oldest rows. A transfer-like row left over waits as a lone leg; any other goes on through the pipeline.
  - **The wait** runs through the row's own date plus 5 days, not from when it arrived, so old imported rows don't wait. A lone Transfer-marked row has no limit: it waits for the household. Manual rows never wait, and zero amounts are never transfers.
- *(agent)* How it runs and what it stores:
  - **When:** the pipeline runs once a whole sync (every account) or file is in, over all its new rows, so whether a pair is strong doesn't depend on which account came first. A row is marked `needs_pipeline` until then; an interrupted sync's rows are taken at the next sync, start or 30-second check. Rows synced or imported before detection existed, and still uncategorized, go through once more at the first start.
  - **Which rows can be legs:** any that isn't split, a leg already, categorized by a person or by Actual's mapping, or on "Decide later". One the app categorized can be, and loses that category. A manual row can be, and keeps the category typed with it while it's only a candidate, not counted as spending meanwhile.
  - **An account's last four digits** come from its name, else from the name the bank connection gives it.
  - **Reasons:** "matched transfer", "possible transfer, not confirmed yet", "looks like a transfer, waiting for its other side until <date>". The wait ends with its last day whether or not anything syncs; the row then goes on without another look for a partner.
  - A lone Transfer-marked row gets the reason "marked Transfer in Actual, with no other side found" and is never categorized by the app. It's under **Lone legs**, however old, never in Review or under **Imported, uncategorized** (the `v_lone_legs` view).
  - A manual **Transfer to…** takes its other leg from the row in that account that is equal and opposite within 5 days, the closest in date, whichever of the two comes first.
- **Card payments:** checking → a tracked card is a transfer like any other; a payment to a card the app doesn't track stays spending.
- **A leg changes or vanishes:** an automatic pair unpairs and the surviving leg is detected again; a confirmed (by a person) or manual pair is kept and flagged **amounts no longer match** (`mismatch_flag`). *(agent)* Only the amount counts as a change. The flag goes when the amounts match again. Deleting a manual **Transfer to…** entry takes back the transfer, and its other leg is detected again; one that lost its other leg takes the next row that fits. Undoing an import takes apart the pairs it linked and the automatic ones; one a person made is kept, with the account it names. A bank row that adopts a manual candidate, or is merged with it, takes its category, so the candidate goes. A pair that comes apart sends its uncategorized legs through the pipeline again.

### 3. Payee review setting

Every payee is set to one of:

- **Auto** (default): the normal cascade.
- **Always review**: never auto-categorized; always to Review, with suggestions and one-tap split. Seeded by the starter categories (see [milestone 1](m1-ledger-import.md#categories)).
- **Never review**: apply the top history pick even when history is mixed; only a first sighting with no history goes to Review.

### 4. Rules

A **rule** is user-approved: when a transaction matches **all** its conditions, take its actions.

- **Conditions:** payee is; raw description contains / matches (case-insensitive regex); amount is / between / in or out; account is; bank category is / contains.
- **Actions:** set category, rename payee, send to Review, add tag, mark as transfer to account X. No split actions in v1.
- **Order:** automatic, by specificity (more conditions and narrower ones first; e.g. payee + amount before payee alone) *(agent: specificity score = number of conditions, then exact before range before contains)*; `priority` breaks ties. No manual ordering.
- *(agent)* Matching: only the **first** matching rule in that order applies; rules don't stack. Score ties go from condition count to the number of exact conditions, then of range ones (payee is, account is, amount is, bank category is are exact; amount between and in/out are ranges; the contains and regex ones are contains). The lower `priority` number goes first, then the older rule.
- *(agent)* Text matching ignores case. Amounts are signed, as stored (money out is negative); **between** includes both ends, in either order; zero is neither in nor out. A rule with no conditions, or an empty contains, matches nothing.
- *(agent)* A regex runs on a linear-time engine (no backreferences or look-around), is 1 to 200 characters, and is refused if it compiles too large (over 1 MiB). The logic is `domain::rules`.
- *(agent)* Taking the actions:
  - A rule has at most one of set category, send to Review and mark as transfer, and one rename. **Rename payee** gives the row another existing payee; no payee is renamed. All the actions of the matching rule are taken together.
  - A rule that only renames or tags passes the row on: the history vote is then the new payee's. If the new payee is an always-review one, the row goes to Review, not to a category.
  - A payee or tags a person set on the row stay. A category that is hidden, or in a hidden group, isn't applied: the row waits, "rule: Fuel, but its category is hidden: Gas".
  - **Mark as transfer** makes a transfer with one side (`matched_by = 'rule'`), to the account for money out, from it for money in; any account can be named. In an account with transactions, the other side is the row that fits, now or when it comes, as for a manual **Transfer to…**, but never one the household said isn't it. It counts as an automatic pair when a side changes or goes. A rule that can't act (the row's own account, a zero amount, or a row a person just unmatched or rejected as a transfer) is passed over for the next that matches.
  - An always-review payee's rows never reach the rules, so none of a rule's actions are taken on them.
  - Rules see new rows only, disabled ones are skipped, and a row with no payee can match too. Changing, disabling or deleting a rule leaves what it did.
- *(agent)* What a rule names is kept while it exists, disabled or not: its category can't be deleted, undoing an import leaves its payees, tags and accounts, and merging a payee points the rule at the kept one.
- *(agent)* `GET /api/v1/rules` lists them in the order they're tried; `POST /api/v1/rules`, `PUT` and `DELETE /api/v1/rules/{id}` and `PUT /api/v1/rules/{id}/enabled` change them. A new rule is enabled. Names are at most 64 characters and needn't be unique; at most 20 conditions and 20 actions; a condition's text is 1 to 200 characters. `priority` isn't offered: every rule has the default.
- Rules are **never created by the app on its own**. It suggests them (below).
- A new or edited rule offers **Apply to N past transactions?**, touching only uncategorized and auto-applied rows.
- *(agent)* Applying to past transactions:
  - **Which:** the uncategorized and auto-applied rows the rule is the first enabled one to match, quiet ones and tracking accounts' included. N counts only the ones it would change, so asking again after applying finds none. Nothing is asked when N is 0, or while the rule is off.
  - **Left out:** rows a person or Actual's mapping categorized, split rows, transfer legs and candidates, rows Actual left undecided or marked Transfer, always-review payees' rows, and rows the pipeline has yet to take (new, or waiting for a transfer partner). A rule whose category is hidden applies to none.
  - **What it does** is what it does to a new row, with one difference: a rule that only renames or tags leaves the category a row has. An uncategorized row it renames gets the new payee's history vote. A row sent to Review loses its category and isn't quiet any more.
  - **Transfers:** a row in a pair a person rejected isn't made one again. The other side a new transfer takes isn't in N.
  - It doesn't count as an edit of the row, records no feedback and can't be undone. `GET /api/v1/rules/{id}/past` counts and `POST` to the same path applies, each resolving to `transactions`; the message afterwards gives the number it changed, which can differ when a sync ran in between.

### 5. Payee history vote

Over the payee's whole history (no window), among rows with a category:

- **Auto-apply** when the top category holds **≥ 90%** of the votes, from the payee's **2nd appearance** (at least one earlier categorized row).
- Below 90% → Review, with the history pick as the first suggestion and reason "mixed history".
- **Splits:** split lines don't vote for the payee; a split row counts as one "mixed" vote. A payee split about **1 in 4** times or more goes to Review automatically (from its 4th appearance *(agent)*).
- Corrections count immediately: history is computed from the current rows, so a fix in Review changes the next vote *(agent: computed on demand, no separate history table)*.
- *(agent)* Uncategorized past rows don't vote and don't count as appearances. A tie for the top pick goes to the category with more votes set by a person, then to the one seen more recently. A payee whose only votes are split rows has nothing to apply: Review, "mixed history", even when set to never review. An often-split payee under **auto** gets the reason "often split: 2 of 7"; under **never review** its top pick still applies. A mixed-history reason names at most three categories, then the split count ("mixed history: 6 Groceries, 3 Household, 2 Dining, 1 split"). The logic is `domain::history_vote`.

### 6. Classifier (suggestions only)

For payees with no usable history: a character n-gram TF-IDF + logistic regression model over the normalized payee, raw description and amount band, written in Rust. It **never auto-applies** in v1 (on the owner's history it was right only 42% of the time top-1, 70% within the top 3, and no confidence level reached 98% precision). Review shows its top 3 when history has nothing. Retrains nightly and after each Review session. A pluggable LLM layer is a possible later addition ([below](#possible-later-an-llm-categorizer-not-v1)).

*(agent)* The model is `domain::classifier`:

- **Features:** 3- to 5-character pieces of each word (word edges included, case and punctuation dropped, digit runs of 4 or more read as one id mark), kept apart for payee and description; the amount's direction and its power-of-two size band. A feature needs 2 rows to count, and the 20,000 most common are kept, which caps a stored model at about 3 MB for 36 categories.
- **Learns from** single-category rows only: no splits, transfers or uncategorized rows, and no hidden categories. Fewer than two categories give no model.
- **Confidence** is calibrated on payees held out of training (1 in 5), since those it's asked about are new. A row with nothing familiar in it falls back to how common each category is.
- **Stored** as versioned bytes. A model from another version, or a truncated or malformed one, is refused and needs a retrain. The same rows in the same order with the same seed give the same bytes.
- **Retrains** (`domain::retrain_schedule`, run by the in-process scheduler) at 03:30 household time, and once a Review session is over: 15 minutes after the last transaction anyone decided in Review. A night missed because the app was off runs 3 minutes after it starts; one missed while the machine slept runs as soon as it wakes. One retrain at a time; what comes due meanwhile runs after it.
- **Each run is recorded** in `classifier_runs` for 90 days, with how many transactions it learned from or why it failed. A failed run leaves the old model, and the next try is the next night or session. One cut short by a restart is done again after it, once. A run that finds too little to learn from isn't a failure: it removes the model, since what that learned is gone.
- **In Review** its three show like history's, with its confidence, rounded. A category hidden or deleted since the last retrain is left out, so there can be fewer until the next; before the first model there are none. A model the app refuses counts as none.
- **Feedback** keeps which one made the first suggestion (`top_suggestion_by`), so the accuracy page can grade the classifier alone, and a pick other than the classifier's guess isn't a correction that suggests a rule.

### 7. Decide

- A rule's set category, or a history vote ≥ 90%, auto-applies: `categorized_by = 'rule'` or `'history'`, with a reason ("rule: <name>", "9 of 10 → Groceries"). Auto-applied rows skip Review; Transactions gets an **Auto-categorized** filter for spot-checks.
- Everything else stays uncategorized and enters Review with its suggestions and the reason it's there.
- *(agent)* The pipeline runs once, when the row is new: not again when it posts, or when later history changes. (A row whose wait for a transfer partner ends, or whose pair comes apart, goes through then.) New rows go oldest first, and the vote counts every other row of the payee as it is then, rows later in date included. Applying a category doesn't count as an edit of the row, and an applied row older than 90 days isn't quiet.
- *(agent)* The transaction detail shows the reason under **Categorized**, or **Not categorized** while the row has no category.
- *(agent)* The payee review setting is its own step ahead of rules, so an always-review payee is never auto-categorized, not even by a rule. A payee with no usable history (no categorized past row) passes on to later steps; if none decides, the row still waits with the vote's reason ("new payee").
- *(agent)* A hidden category, or one in a hidden group, is never auto-applied from history: the row waits, "usual category is hidden: Groceries". Its votes stay in the tally, so one correction doesn't look like clean history.
- *(agent)* An Actual import matching a row under **Decide later** or **Transfer** clears a `history` or `rule` category (never a `user` one); undoing the import restores it.

### User choices win

A category a person set (`categorized_by = 'user'`) is never overwritten by rules, the pipeline, re-checks or imports. "Apply to past" touches only uncategorized and auto-applied rows, and not those kept in the [history re-check](#history-re-check) *(agent)*.

## Rule suggestions

The app proposes a rule when:

1. the same payee is corrected to the same category **twice**;
2. a payee's categories split cleanly by amount (e.g. under $10 → Fast Food & Coffee, otherwise Gas);
3. an always-review payee gets the same category **5 times in a row** (suggest a rule plus dropping always-review);
4. History re-check **Keep** decisions split cleanly by a condition;
5. an imported Actual rule qualifies (below).

A suggestion shows as a **Make a rule?** card right after the action that triggered it, and waits in a list at the top of the Rules screen. Accepting takes one tap and opens the rule pre-filled and editable. Dismissed suggestions don't come back for the same trigger *(agent)*.

*(agent)* How the first four triggers work (`domain::rule_suggestions`; `db` keeps them in `rule_suggestions`):

- **When:** a payee's suggestions are worked out again each time a person decides one of its transactions (a pick, a split, an edit of a manual row, Review's Undo, a fix or keep in the history re-check) and when payees are merged. One that no longer holds goes, so undoing the pick that brought a suggestion takes it back; deleting transactions, undoing an import, giving a transaction another payee and hiding a category do too. Giving a whole "From Actual, undecided" group its category doesn't suggest anything by itself.
- **A correction** is a change of a category the transaction had, or a pick in Review other than the first suggestion. Going along with the first suggestion, or picking for a payee with no history, isn't one. Each transaction counts once, while it's still in that category. If a payee was corrected twice to several categories, one is suggested: the one corrected to last that wasn't dismissed, so dismissing it brings the next. The first suggestion is kept with the pick (`top_suggestion_id`).
- **A clean split by amount** is exactly two categories, at least 3 transactions in each, all money out or all money in, no amounts overlapping and no split transactions. It makes two suggestions: payee and amount under the boundary → one category, and payee alone → the other, which is the "otherwise", since the narrower rule is tried first. The boundary is the roundest number between the two sides, nearest halfway. A payee that splits this way isn't suggested one category for repeated corrections.
- **5 in a row** are the 5 transactions a person decided last; a split one ends the run. No rule reaches an always-review payee, so this is the only trigger for one, and changing its setting drops what the new setting makes pointless.
- **Keeps that split cleanly:** at least 2 rows kept in one category that holds fewer than half of the payee's rows, all meeting one condition that none of the payee's rows elsewhere (split ones included) meets. The condition is the first of these that works: money in or out, an amount range, the account, the bank's category; the description isn't tried, as the payee mostly comes from it. A range runs to a round number short of the nearest other row, or to 1,000,000.00 on the side where there's none, since a rule's amounts always have two ends. Rows in that category not kept yet don't count either way. Each category kept this way has its suggestion. A clean split by amount covers the keeps, so it's suggested instead; repeated corrections are suggested as well, except to the same category, even once the narrower suggestion is accepted or dismissed.
- **Not suggested:** a hidden category; one the household has a rule for (on or off) with the same payee and kinds of condition (except for 5 in a row, since that rule does nothing while the payee is always reviewed); one accepted before. Dismissing holds for that payee, trigger and category, even if the boundary moves. Dismissing the under-the-boundary half of a split takes the "otherwise" with it, but not the other way round.
- A suggestion doesn't keep its category from being deleted: it goes too. Merging payees moves them, dismissed ones included.

*(agent)* Deciding on one (`GET /api/v1/rule-suggestions`):

- **The card** says the rule in words, with **Accept**, **Dismiss** and **Later**, which leaves it in the list. It shows in Review before the next transaction, and in a transaction's detail under the form. Only what the action just brought is offered, for that payee; one left for later isn't offered again, nor is the next category that dismissing brings: both wait in the list. If an action brings two (a split by amount), the second follows the first. Undoing the pick takes the card away. Like a new Review card, it ignores presses for its first 0.4 seconds.
- **Accept** opens the rule's form where the card is, or above the rules on the Rules screen, named "<payee>: <category>". Nothing is settled until it's saved; Cancel leaves the suggestion waiting. Saving adds the rule as edited and settles the suggestion (`POST /api/v1/rule-suggestions/{id}/accept`), then offers past transactions as for any saved rule.
- **5 in a row** also says that accepting stops always reviewing the payee: saving sets it back to Auto.
- **Dismiss** doesn't ask first (`POST /api/v1/rule-suggestions/{id}/dismiss`). Both answer `404` when someone settled it already.

**Actual's rules** are not imported: payee history already reproduces "payee is X → category Y" rules, and old rules often contradict each other. The one exception, a general check: an Actual rule becomes a queued suggestion when its conditions are all-of a payee match (`is` / `oneOf`) plus an amount condition, its only action is set category, and that category was mapped to a real app category (not Decide later, not Transfer). Approximate amounts become a range. Rules with notes conditions or note actions never qualify. The import's Done step reads "Actual's N rules weren't copied, since payee history covers them. M rules suggested." These suggestions aren't counted on the Finish your import card.

*(agent)* Details (`domain::actual_rules`):

- Exactly one payee condition and one amount condition, and one action. A set category that a template or formula works out, or that's for a split's line, doesn't qualify. Merged payees and categories count as what they were merged into. A deleted category, and a payee that's deleted or another account, don't qualify.
- Amounts match what Actual matches: "approximately" is 7.5% either way, "inflow" and "outflow" look one way only, and without either the amount is signed. "More than" and "less than" end at 1,000,000.00.
- A rule for several payees (`oneOf`) becomes one suggestion for each, as an app rule names one payee; **M** counts suggestions, so it's how many the list gained. **N** counts Actual's live rules, the ones that qualify and schedules' own included.
- Left out: a payee the app doesn't have (none of its rows came in) or that's always reviewed; a hidden category; a rule the household has already; and one suggested by an earlier import, whatever became of it. Dismissing one doesn't hold for the payee's other amounts.
- They stay as they are when the payee's transactions are decided. They go when the import is undone (`rule_suggestions.batch_id`), the category is hidden or the payee is set to always review; merging two payees leaves one of two that say the same.
- The Done step says nothing of rules when Actual has none, leaves out "M rules suggested." when M is 0, and otherwise links to **See suggested rules**.

## Review

The **Review inbox** is every uncategorized transaction on a budgeted account that isn't a transfer leg or Transfer candidate, isn't waiting for a transfer partner, isn't quiet, and isn't an Actual "Decide later" row (the `v_review_inbox` view). Tracking-account rows never enter Review *(agent: their activity never counts toward budgets)*. Oldest first. The Review tab shows the count as a badge. *(agent)* The badge reads "99+" past 99 and goes at zero; the sidebar's Review item carries it too. `GET /api/v1/review` pages the inbox, each row with its reason, its payee's review setting and at most three suggestions, worked out when asked for: the payee's history categories by votes, hidden ones left out, with their share of the votes as the confidence. When history has nothing to suggest, or the row has no payee, they're the classifier's top three. `GET /api/v1/review/count` is the badge's.

**Layout: one transaction at a time**, same on phone and desktop (desktop centres the card *(agent)*):

- A big card: payee, raw description, date, account, amount, and why it's here ("always-review payee", "mixed history: 6 Groceries, 3 Household", "new payee").
- The top suggestions as large buttons with their confidence; **Other category** opens a searchable picker.
- **Split**, **Transfer** (pick the other account), **Skip** (to the back of the queue for this session only).
- **Always review <payee>** checkbox.
- A "Same as <payee>? Merge" prompt when the normalizer found a look-alike.
- A progress bar, and **Undo** for the last action.
- After a pick that triggers a rule suggestion, the **Make a rule?** card appears before the next transaction.

*(agent)* A pick is saved as the person's own choice (`PUT /api/v1/transactions/{id}/category`), and the next card comes once the inbox has reloaded, so its suggestions count the pick just made. A card stays put when a sync brings an older transaction (as long as it's still among the 20 oldest), and a new card's suggestions and Skip ignore presses for their first 0.4 seconds, so a double press can't categorize or skip the next one. A pick that fails says why on the card. The picker is a sheet on a phone and a dialog on a desktop: the categories under their groups, found by any words of either name ("food gro"), hidden ones left out; the first match is highlighted, the arrows move and Enter picks. After a pick the focus goes to the next card's payee. **Open the transaction** leads to its detail in Transactions.

*(agent)* The controls around the pick:

- **Skip** lasts while Review is open: reloading or leaving the screen forgets it. Skipped ones come back after every other, those further down the inbox included, in the order they were skipped; the only one left can't be skipped.
- **Undo** takes back the last pick, split, transfer or skip, one step, and says which. The transaction is on the card again. A pick or split is undone exactly: reason, last change and split lines as before, and its feedback row goes (`POST /api/v1/review/{id}/undo`, from what `review_undos` kept). `409 cant_undo` when the row changed since or someone else decided it. The checkbox is undone by unticking it, and a merge can't be undone.
- The **progress bar** counts the picks, splits and transfers made since Review was opened, out of those and what still waits. A skip doesn't count.
- **Split** opens the split sheet; saving brings up the next card.
- **Always review <payee>** saves as soon as it's ticked, and this transaction stays. Unticking puts back the setting it had when ticked here, else Auto.
- **Same as <payee>? Merge** offers the closest look-alike and asks first, as on Rules & payees. The transaction then shows under the kept payee, with its suggestions.
- **Transfer** asks which account, any but the transaction's own, closed ones last, and brings up the next card (`PUT /api/v1/transactions/{id}/transfer`, `409 already_decided` for a row with a category, split lines or a transfer). It's a transfer with one side, like a manual row's **Transfer to…**; the other fills in from the row that fits in that account, now or when it comes. Undo puts the transaction back exactly; a row that had become the other side goes through the pipeline's steps after transfer detection.

**Split sheet** (bottom sheet on phone, dialog on desktop): lines of category + amount, a **Rest** button filling the remainder into a line, a running **Remaining** total; Save stays disabled until the lines sum to the transaction amount.

*(agent)* The sheet opens from **Split** beside the category in a transaction's detail, or **Edit split** on a split row, on any row that isn't a transfer leg; **Fix the split** opens it too. A row that isn't split starts with two lines, the first in the category it has. Amounts are typed in the transaction's direction, a minus for a line going the other way; Remaining reads the same way, with a minus once the lines are over; and each line takes an optional memo. No line may be zero. What Save still waits for is said in words. Saving gives the row the reason "Set by <name>" and records feedback when it had a category (`PUT /api/v1/transactions/{id}/splits`, `409 transfer_leg` for a leg); one line leaves the row unsplit in that category. **Edit** on a manual row puts all of it in the category or transfer chosen there, replacing a split, and says so; Undo after deleting a split manual row brings its lines back.

**Uncategorized** rows count toward spending as a temporary "Uncategorized" line, so totals never look better than reality.

## Transactions: editing arrives

Transactions become editable: category (or split), payee (rename or pick another), memo, tags, exclude from budget. Every category change by a person sets `categorized_by = 'user'` and records a `categorization_feedback` row. *(agent)* The category is set in the transaction's detail, on any row that isn't split or a transfer leg, manual rows included; it can be changed but not cleared. Picking the category a row already has changes nothing and records nothing. Moving a From Actual, undecided group, editing a manual row and turning a split into one category record feedback too. Deleting a category that only feedback still names empties those references. New filters: **Auto-categorized**, **Imported, uncategorized**.

*(agent)* Payee, memo, tags and exclude from budget are edited in the same form, on every row, split rows and transfer legs included; only what was changed is written (`PATCH /api/v1/transactions/{id}`). Typing a payee name picks the payee of exactly that name, else the one a payee of that name was merged into, or adds one, and repoints this row only: no payee is renamed. An empty payee or memo clears it, and a name that finds the payee the row has changes nothing. A payee, memo or tags a person set are flagged (`payee_edited`, `memo_edited`, `tags_edited`); editing a manual row flags only the ones whose value it changes, and nothing clears a flag. Sync and re-imports leave what was set: a re-import of the Actual export fills no memo and adds no tags on a row whose memo or tags a person set, and keeps its payee. Undoing an import puts back what that import filled, except a flagged payee, memo or tags, and a category (with its split lines) that is `categorized_by = 'user'`; a payee a person picked isn't deleted by the undo, even when its row is. **Auto-categorized** lists rows a rule or payee history categorized. **Imported, uncategorized** lists the `review_quiet` rows that still have no category, no split and no transfer, and that Actual didn't mark Transfer.

## Transfers screen

Under Money (desktop sidebar) and More (phone). Sections: **Transfer candidates** (suggested pairs, each with Confirm / Not a transfer), **Lone legs** (Pick a category / Transfer to a balances-only account), and recent matched transfers with **Unmatch** *(agent)*.

*(agent)* The screen's finer points:

- **Confirm** makes the pair a person's: neither side has a category any more, a manual row's typed one included, and a later change flags the pair rather than taking it apart.
- **Not a transfer** and **Unmatch** send each leg through the pipeline's steps after transfer detection, so neither waits for another partner. A row Actual marked Transfer goes under **Lone legs** instead, never categorized by the app. The pair is remembered (`rejected_transfers`): the two are never paired again and don't count as each other's rivals, so either can still pair with its real other side.
- **Lone legs** lists the rows waiting for their other side and the ones Actual marked Transfer, newest first, each with why it's here, tracking accounts' included: a move into one is half of a transfer all the same. **Transfer to…** (**from** for money in) offers the balances-only accounts, closed ones last. Either choice is the person's own, and a transfer made here is under Recent transfers.
- **Recent transfers** lists the 50 newest, whoever matched them, those with only one side in the app included, so any can be unmatched. Those flagged `mismatch_flag` come first, all of them, saying "The amounts no longer match" or "One side is gone".
- Each side opens its transaction. There's no Undo: a wrong Confirm is unmatched here; after a wrong Not a transfer, the two rows are categorized like any others.
- `GET /api/v1/transfers` lists all three; `POST /api/v1/transfers/{id}/confirm`, `/reject` and `/unmatch` decide, with `409 transfer_changed` when the pair was decided since.

## Rules & payees

**Settings › Rules & payees.** Suggested rules first (Accept / Dismiss), then rules (name, conditions summary, actions, enabled toggle; edit, delete), then payees (search; review setting; merge; aliases).

The page is at `/settings/rules`; the search matches any part of a payee's name, ignoring case, and a setting saves as soon as it's picked *(agent)*.

**The rules list** *(agent)*:

- Rules show in the order they're tried, each in words: "If payee is Corner Market and amount is from −$20.00 to −$5.00", "Then set category to Groceries, add tag #weekly". A category's group is added when another group has one of the same name.
- **Enabled** saves as soon as it's picked, and goes back if it couldn't be saved. **Delete** asks first, since it can't be undone.
- **New rule** and **Edit** open a form above the list: a name, conditions and actions, each a kind and its value, with **Add** and **Remove**. Amounts are typed without a sign after **Money out** or **Money in**; a minus makes one go the other way, for a range across zero. A tag must exist already. The payee is one of the household's, found by typing part of its name.
- Until there are any, the suggested rules say "No suggestions yet." and the rules "No rules yet."

**Merging and aliases** *(agent)*:

- A payee's name opens its aliases ("Spellings") and **Merge into**. A payee with a look-alike also shows "Same as <payee>? Merge" under its name. Every merge asks first and can't be undone. Opening a merge moves focus to the confirmation and scrolls it into view; afterwards focus goes to the message saying what moved.
- The kept payee keeps its name and review setting; the confirmation says so when the two settings differ. The merged one's transactions, aliases, dropped rows and import undo records move to it, its name becomes an alias, and it's removed. A payee that looked like the merged one now looks like the kept one (the newer of the two suggests the older, so they never suggest each other); the merged one's own suggestions go.
- A name typed by hand, or in an Actual import, resolves by a payee's exact name, then by the names of merged payees. Aliases are bank text and apply to bank rows only, so a payee named like another's bank text stays its own.
- A merge never takes an alias from a third payee. That payee keeps its bank spelling, and the merged name still resolves to the kept one when typed or imported.
- Removing a spelling also forgets a merged name of that spelling.
- An added alias is stored as a new row would spell that bank text. One that another payee has, or with nothing left after cleaning (only store numbers or ids), is refused.
- Undoing an import deletes a payee only if that import (or one already undone) made it, nothing uses it, and the household hasn't changed it (review setting, a spelling added or removed, a merge). Payees made before this was recorded are kept.
- `GET /api/v1/payees` lists each payee's `look_alikes`, closest first (most leading words shared, then oldest), for this page (which offers the closest) and the Review card.

## History re-check

Proposes fixes for past categories that disagree with a payee's strong majority. Runs after the Actual import and from a **Re-check history** button under More. **Nothing changes without approval.**

- Computed in app categories (after the Actual mapping), so the mapping decides what gets flagged. Undecided rows don't vote; Transfer-marked rows are excluded.
- A payee qualifies with **≥ 5** categorized rows and a top category holding **≥ 70%**. Rows in other categories are flagged, except a run of **≥ 3** most-recent rows in one new category, which counts as a deliberate switch.
- Rows the user kept are never flagged again (`recheck_keeps`).
- *(agent)* It's worked out from the rows as they are now each time it's asked for (`GET /api/v1/history-recheck`), and nothing but the keeps is stored. An Actual import does it last, over the whole history, and answers with the counts. The logic is `domain::history_recheck`.
- *(agent)* The oldest-to-newest order is by date, then by the order rows came in. A row a person categorized can be flagged too: only a **Keep** exempts it, and nothing changes until approved. A kept row still counts toward the 5, the 70% and a switch. The exempt run is only the run: an earlier stray row in the same category is flagged.
- *(agent)* Split rows and transfer legs, candidates included, neither count nor get flagged. A payee whose usual category is hidden, or in a hidden group, gets no proposal.
- *(agent)* A keep goes to the row that a merge of duplicates leaves, whichever category it ends up with, and comes back with a restored row that the bank dropped.

**Screen: grouped by payee.** One card per payee: "Usually Gas (47 of 49). 2 are labelled otherwise." with **Fix all → Gas**, **Keep all**, **One by one** (expands rows with date, amount, current → proposed, and Fix / Keep each). A **history** link opens the payee's transactions with the flagged rows highlighted. Fixes set `categorized_by = 'user'`. When kept rows split cleanly by a condition, the card offers **Make a rule?** *(agent: shown in the card's place, before the other cards, as after a fix)*.

*(agent)* Details of the screen (`/history-recheck`, titled History re-check; **Re-check history** is in More's list and the desktop sidebar):

- Opening it runs the re-check; there's nothing else to start. When some of a payee's other rows were kept or are a recent switch, the card says "3 are labelled otherwise, 1 to check." so its numbers add up.
- **Fix** and **Keep** (`POST /api/v1/history-recheck/fix` and `/keep`) send each row with the category it was listed in, and a fix the category proposed. All of them happen or none: if one isn't flagged just so anymore, the answer is `409 recheck_changed` and the list reloads.
- A fix is a correction like any other: it records feedback, so two for a payee can bring **Make a rule?**, shown before the other cards. There's no Undo; a category can be changed again in the transaction's detail.
- A kept row's category isn't changed by "Apply to past" either, whoever set it.
- After a decision the focus goes to the row or card that took its place, and presses are ignored for 0.4 seconds, as what's under the finger has moved.
- **History** opens `/transactions?payee={id}&likely_slips=true`: the payee's transactions, each flagged one with a bar and a "Likely slip" badge. The payee is a new filter there (`payee` in the API), shown as a chip to remove; it isn't offered as a list to pick from.

**Import Done step** gains the re-check result: "N likely slips across M payees" with **Review fixes** / **Later**. *(agent)* The counts are over the whole history, not only the import. With none, the line isn't shown. **Review fixes** opens the screen; **Later** puts the two buttons away and the line adds "Re-check history has them when you're ready."

## Accuracy

**More › Categorizer accuracy.** Last 90 days: rows auto-applied; the share of auto-applied rows later changed, by layer (rule / history); how often the top Review suggestion was picked (the classifier's report card). A warning shows when the changed share is above 2%. Below that, an all-time chart of overall accuracy by month. Nothing self-adjusts: thresholds change only in code.

*(agent)* How it counts (`GET /api/v1/categorizer-accuracy`; the rules are `domain::accuracy`):

- **When** a transaction was auto-applied is when the app got it, not its own date, so old rows in a new bank file count as recent. Months are in the household's timezone.
- **Changed** means a person has it in another category now, or split it, however often they did. One put back where the app had it doesn't count. The layer is the one that categorized it before the first change. One later paired as a transfer leaves the count.
- **The warning** is about both layers together, and shows above 2%, not at it. It leads to Rules & payees, where a wrong rule or a payee's review setting is changed.
- **First suggestions** are shown apart for history and the classifier, each as picked out of those decided with one there. Splits and transfers don't count.
- **The chart** is the share of each month's auto-applied transactions not changed since, one line, with the numbers in a table under it. Its scale starts at the multiple of ten at or below the lowest month, 90% at most. Pointing at or tapping the plot shows the nearest month's numbers. A month with none has no point.
- With nothing auto-applied yet, the page says so.

## Possible later: an LLM categorizer (not v1)

*(Owner idea, not agreed or scheduled; recorded so its implications aren't lost. Nothing here is built or promised.)*

A server could be configured with an LLM, local (an Ollama-style server) or hosted, that categorizes transactions the history vote can't, as far as it can be trusted to. It would be a pipeline layer after step 5 and before or beside the classifier of step 6, switched on by configuration, off by default.

Implications to settle before building it:

- **Privacy.** A hosted model sends payees, descriptions and amounts off the household's machine. That cuts against the home-network-only stance (see [Users and scale](README.md#users-and-scale)), so a hosted model needs an explicit opt-in naming what leaves; a local model doesn't. Send the minimum (normalized payee, amount band, the category list), not account names or balances.
- **Trust.** It starts suggestions-only, like the classifier. Auto-apply needs the same bar as everything else (about 98% precision, measured), and the accuracy screen would report it as its own layer so the owner can see whether it earns that. Thresholds stay in code. A person's choice still wins ([User choices win](#user-choices-win)).
- **Plugin shape.** Prefer a narrow `Categorizer` trait in `domain` with the HTTP client in an adapter crate (the way `simplefin` is split), talking to an OpenAI-compatible endpoint, over dynamic loading of plugins. That keeps `domain` free of network and async code ([ADR-0007](../adr/0007-generated-api-contract.md)) and covers both local and hosted models with one adapter.
- **Cost and speed.** A call per new transaction is slow and, if hosted, costs money. Cache by normalized payee: the answer is per payee, not per row, so each payee is asked about once.
- **Determinism and tests.** Model output varies. Tests use a fake model server, like the fake SimpleFIN Bridge, and the pipeline treats any failure or timeout as "no suggestion", never as a blocked sync.
- **Portability.** No endpoint, key or model name in the repo or defaults ([ADR-0008](../adr/0008-nothing-personal-in-the-repo.md)); all of it is configuration, and the key is a secret.
- **Interaction with step 6.** The n-gram classifier could stay as the offline fallback, or be retired if the LLM beats it on the accuracy screen.
