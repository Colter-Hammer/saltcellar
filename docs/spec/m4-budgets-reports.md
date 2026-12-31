# Milestone 4: Budgets, Overview, reports

**Goal:** set targets, see at a glance how the month is going, and answer "where does the money go?". Priority among reports: spending by group (with drill-down), budget vs. actual, then cash flow; trends after. All of them work on a phone.

**Done when:** budgets can be set up and edited, the Budget screen and Overview show real numbers, the four reports work on phone and desktop, Overview becomes the landing screen, and the Playwright smoke test covers setting a budget and seeing it on Overview.

## Budgets

A **budget** is a spending target for a category or a category group over a period, compared with actual spending. Tracking-style: nothing carries over (funds, in milestone 5, are the exception).

- **Group budget** = an overall cap. **Category budget** = a limit within its group's cap. Warn (don't block) when a group's monthly category targets add up to more than the group's target.
- **Period:** monthly, or fixed windows of N months anchored at a chosen start month (e.g. a quarterly water bill: Feb–Apr, May–Jul…; car insurance every 6 months from July).
- A category budget on a **multi-month window** is judged against its own window only and **doesn't count toward its group's monthly cap**: the group's monthly spending leaves out categories budgeted over multi-month windows *(agent: the interpretation for spending; the agreed rule is about the cap)*.
- **Repeating** (default) or **one-time** (exactly one window, e.g. new tires).
- **Target changes apply forward** from the window chosen; earlier windows keep their old target. A **one-off override** changes a single window ("December: Gifts $600").
- Budgets are on expense groups and categories only *(agent)*.
- A group or category has at most one active budget covering any window; an overlapping one is refused, naming the budget there. A one-time budget may sit in a window no other covers *(agent)*.
- **Removing** a budget archives it: the window under way then stays whole, no later one exists, and earlier ones keep their targets. A new budget may then cover the same months; where two of one group or category do, the newest counts, so a replacement started in a past month hides the old targets from then on. A removed budget whose category has since moved to income counts nowhere *(agent)*.
- **From now on** replaces the targets set to start later and the chosen window's override; later overrides stay. A removed budget can't be changed *(agent)*.
- The cap warning comes with every save: a new budget or **From now on** names the first month over the cap, from the window saved on; **This window only**, or saving a one-time budget, judges that window's first month. Removed budgets don't count toward it *(agent)*.
- A group or category with an active budget can't be deleted, nor its category moved to an income group. Removed budgets are deleted with what they were for *(agent)*.

**What counts as spent** in a window: the category's lines from `v_category_lines` dated inside the window, sign flipped so spending is positive. Pending rows count right away; refunds reduce spending; split lines count in their own categories; transfer legs and Transfer candidates don't count; uncategorized rows show as a temporary **Uncategorized** line.

**A month's totals** (Budget screen and Overview). The month's **total** sets the monthly budgets against the spending they cover: each group's budget, plus the monthly category budgets in groups without a monthly one; without any monthly budget there's no total. Expense spending no budget covers is **Not budgeted**. Spending only multi-month budgets cover is in neither, but has its own figure, so total spent + Not budgeted + multi-month + Uncategorized is all of the month's spending. A group budget over several months takes in everything spent in its group during its window, categories with their own multi-month budgets included: only a monthly cap leaves those out *(agent)*.

**Pace.** Each bar carries a "today" tick at the share of its window that has passed (in the household timezone). Status: **Over** (spent > target), **Ahead of pace** (spent share of target is more than 10 points ahead of the elapsed share *(agent)*), **On track**. The elapsed share counts today: a window's first day is one day's share, its last day all of it *(agent)*. With a target of zero, any spending is **Over**, and nothing spent is **On track** with a plain accent bar *(agent)*.

### Budget setup

A form (sheet on phone, dialog on desktop), opened from the Budget screen or **Settings › Budgets**: what it's for (a group or a category), amount, period (monthly / every N months), first window's start month, repeating or one-time. Editing asks **From now on** or **This window only**. A side panel shows the group's cap against its category limits. The **Save for this** toggle (turns the budget into a sinking fund) appears in milestone 5.

- Editing changes the amount only; what the budget is for, its period, start and repeating are shown, not edited. The window to change is picked from a year back to two ahead, opening on the month on screen's. Neither **From now on** nor **This window only** is preselected. A one-time budget has one window, so it isn't asked *(agent)*.
- The start month is picked from two years back to three ahead; a period is 1, or 2 to 120 months *(agent)*.
- The side panel judges the first month of the window being saved. The server's warning, which may name a later month, shows after saving *(agent)*.
- Opened for a group or category that has an active budget, the form changes it; else it adds one *(agent)*.
- **Settings › Budgets** lists active budgets in the categories' order. One with no window this month shows the target it starts with, or ended with. Hidden groups and categories aren't offered for a new budget *(agent)*.

### Budget screen

Two views of the same screen, switchable, **nested bars by default**:

- **Nested bars:** each group with its cap bar, category limit bars nested beneath, multi-month budgets labelled with their window.
- **Sorted by risk:** a flat list in three sections, Over / Ahead of pace / On track, with a strip of group bars on top.

A month picker moves between windows, so the same screen is the budget-vs-actual history *(agent)*. Tapping a row opens its edit sheet; tapping the spent amount opens Transactions filtered to that category and window.

- The month is in the address, left out for the current one; the picker lists three years back to one ahead. Only the current month shows the "today" ticks *(agent)*.
- The month's total is above the groups; below them, **Uncategorized**, **Not budgeted** and **Only in budgets over several months**, each while it isn't zero *(agent)*.
- A group is listed when it or one of its categories has a budget in the month, hidden ones included and marked **Hidden**. Without a group budget it shows what it spent and no bar. A removed budget shows **Removed** and opens no form *(agent)*.
- A bar near its limit and ahead of pace says both *(agent)*.
- Sorted by risk, the strip holds the group budgets and the sections hold the category budgets, each row naming its group; a group without a budget has no line there. Over is ordered by the amount over, the other sections by how far the spent share is ahead of the time passed; ties keep the nested order. Empty sections are left out, and the chosen view is remembered on the device *(agent)*.
- A spent amount opens Transactions for its window with **Counts in budgets** on, so excluded rows, transfers and tracking accounts are left out; a note says why the rows needn't add up at a glance (a split row shows its whole amount; money in counts against spending). A group's link also leaves out the categories its monthly cap leaves out. The total, **Not budgeted** and multi-month figures have no link, as no one filter picks what they span *(agent)*.

## Overview

The landing screen from this milestone on. **Glance cards**, each linking to its screen:

- **This month:** spent vs. the month's total budget, with the pace tick.
- **Review:** count waiting, with **Start review**.
- **Groups:** a bar per budgeted group.
- **Cash flow:** a small chart of the last 6 months *(agent: 6)*.
- **Funds:** balances (from milestone 5).
- **Get started** checklist while setup is incomplete: add accounts (bank connection, file import or manual), use starter categories or import from Actual, set budgets, invite people (from milestone 6). Each item ticks itself off when done; the card can be dismissed *(agent)*.
- **Finish your import** while there's anything left from the Actual import: undecided rows, re-check fixes waiting, and imported uncategorized rows. Disappears when all are empty.

## Reports

Under Reports in the desktop sidebar; on phone under More. Each has a period picker (this month, last month, last 3/6/12 months, this year, custom) *(agent)*.

The period is in the address, the report's default left out; changing it adds no history entry, as the Budget screen's month doesn't. A named period is whole months: **Last N months** is the current month and the N − 1 before it, and **This year** runs from January to the end of the current month. **Custom** starts from the days shown before it was picked. Spending opens on **This month** *(agent)*.

- **Spending:** a donut plus a ranked list by group; tap a group → its categories → their transactions. Uncategorized shows as its own slice.
  - The ranked list counts expense-group and uncategorized lines, so its rows add up to the total shown. A group's share is of what the rows that spent something add up to; a row with more money in than out shows **Net money in** instead of a share, and the others stay whole. A group's categories take shares of the group the same way *(agent)*.
  - Groups and categories with no line in the period aren't listed; hidden ones with lines are *(agent)*.
  - The open group is in the address with the period. A category, and Uncategorized, open Transactions for the period with **Counts in budgets** on *(agent)*.
  - The donut shows only on the top level, never inside an open group *(agent)*.
  - Uncategorized’s slice is the muted text color, `--muted-foreground` *(agent)*.
  - Rows with net money in have no slice; while the donut shows with one, a line under it reads `Anything with net money in has no slice.` *(agent)*.
  - Tiny slices are drawn at least 3 degrees wide *(agent)*.
  - On phones, ECharts’ wider touch target near the ring is kept, to make thin slices easier to tap *(agent)*.
  - The donut has no tooltip or legend: the ranked list is the legend *(agent)*.
- **Budget vs. actual:** the Budget screen with its month picker (above).
- **Trends:** pick groups; 12-month lines with each group's average as a dashed line; a table of each month against the average.
- **Cash flow:** monthly bars for **Income**, **Spending** and **Saved**, with a **Left over** line, and a monthly breakdown table.
  - The period picker opens on **Last 6 months** *(agent)*.
  - The table is newest first, and a month opens to its parts: Income by category, Spending by group plus Uncategorized *(agent)*.
  - Under a negative Saved it says `Taken out of savings`; under a negative Left over, `More out than in` *(agent)*.
  - The household's current month reads `Dec 2026 so far`; other months only the month *(agent)*.
  - The chart has no tooltip: the table has the numbers *(agent)*.
  - Saved is the muted text color and Left over the text color *(agent)*.
  - Chart month labels carry the year on a second line: on the first month and each January up to 6 months, and on every label beyond that *(agent)*.

**Cash flow definitions** (budgeted accounts only):

- **Income** = lines in income-group categories.
- **Spending** = lines in expense-group categories plus Uncategorized, sign flipped.
- **Saved** = net money moved from budgeted into tracking accounts (`v_saved_lines`); money coming back out is negative Saved, never income.
- **Left over** = Income − Spending − Saved.
- Cash flow takes days `from` to `to` like the Spending report and lists every month they touch, counting only days inside the range, up to 600 months *(agent)*.
- A transfer whose legs fall in different months counts once, in the month the money left the from account; a transfer with one leg counts in that leg's month *(agent)*.
- A transfer's leg left out of budgets still counts as Saved *(agent)*.
- Income is broken down by category, and Spending by group plus Uncategorized *(agent)*.

Keep the data these reports read; later reports (net worth, sinking fund progress, play money remaining, merchants, budget history timeline, drift) build on it.
