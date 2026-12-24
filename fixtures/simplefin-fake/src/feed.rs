//! What `GET /accounts` answers, per scenario. All of it is made up.

use serde_json::{Value, json};

use crate::Scenario;

/// The fake's "now": 2026-10-28 09:00:00 UTC, in epoch seconds.
pub const NOW: i64 = 1_793_178_000;
const DAY: i64 = 86_400;

/// The parameters the live Bridge honours.
pub struct Query {
    pub version2: bool,
    pub pending: bool,
    /// Epoch seconds; rows transacted before it are left out.
    pub start_date: Option<i64>,
    /// Epoch seconds; rows transacted at or after it are left out.
    pub end_date: Option<i64>,
}

impl Query {
    pub fn parse(query: &str) -> Query {
        let mut parsed = Query {
            version2: false,
            pending: false,
            start_date: None,
            end_date: None,
        };
        for pair in query.split('&') {
            match pair.split_once('=') {
                Some(("version", "2")) => parsed.version2 = true,
                Some(("pending", "1")) => parsed.pending = true,
                Some(("start-date", value)) => parsed.start_date = value.parse().ok(),
                Some(("end-date", value)) => parsed.end_date = value.parse().ok(),
                _ => {}
            }
        }
        parsed
    }
}

struct Row {
    id: &'static str,
    /// Days before `NOW` it was transacted, and when it posted.
    transacted_days_ago: i64,
    posted_days_ago: i64,
    amount: &'static str,
    description: &'static str,
    payee: &'static str,
    pending: bool,
}

impl Row {
    fn json(&self, now: i64) -> Value {
        let mut row = json!({
            "id": self.id,
            "posted": now - self.posted_days_ago * DAY,
            "amount": self.amount,
            "description": self.description,
            "payee": self.payee,
            "memo": "",
            "transacted_at": now - self.transacted_days_ago * DAY,
        });
        if self.pending {
            row["pending"] = json!(true);
        }
        row
    }
}

const fn posted(
    id: &'static str,
    days_ago: i64,
    amount: &'static str,
    description: &'static str,
    payee: &'static str,
) -> Row {
    Row {
        id,
        transacted_days_ago: days_ago,
        posted_days_ago: days_ago,
        amount,
        description,
        payee,
        pending: false,
    }
}

struct Account {
    id: &'static str,
    /// `None`: the fake's own currency.
    currency: Option<&'static str>,
    conn_id: &'static str,
    name: &'static str,
    balance: &'static str,
    rows: Vec<Row>,
}

/// The extra checking rows a scenario adds on `day`.
fn scenario_rows(scenario: Scenario, day: u32) -> Vec<Row> {
    match scenario {
        Scenario::PendingPosts => vec![Row {
            id: "TRN-demo-pend-1",
            transacted_days_ago: 1,
            posted_days_ago: i64::from(day != 0),
            amount: "-23.40",
            description: "DEMO PHARMACY",
            payee: "Demo Pharmacy",
            pending: day == 0,
        }],
        Scenario::PendingAmountChanges if day == 0 => vec![Row {
            id: "TRN-demo-tab-1",
            transacted_days_ago: 1,
            posted_days_ago: 0,
            amount: "-40.00",
            description: "DEMO BISTRO",
            payee: "Demo Bistro",
            pending: true,
        }],
        Scenario::PendingAmountChanges => vec![posted(
            "TRN-demo-tab-2",
            1,
            "-48.00",
            "DEMO BISTRO",
            "Demo Bistro",
        )],
        Scenario::IdReissued => vec![posted(
            if day == 0 {
                "TRN-demo-cafe-2"
            } else {
                "TRN-demo-cafe-3"
            },
            2,
            "-4.50",
            "DEMO COFFEE ROASTERS",
            "Demo Coffee Roasters",
        )],
        Scenario::IdsReissuedTogether => {
            let (older, newer) = if day == 0 {
                ("TRN-demo-park-1", "TRN-demo-park-2")
            } else {
                ("TRN-demo-park-3", "TRN-demo-park-4")
            };
            vec![
                posted(older, 3, "-6.00", "DEMO PARKING", "Demo Parking"),
                posted(newer, 2, "-6.00", "DEMO PARKING", "Demo Parking"),
            ]
        }
        Scenario::PendingDropped if day == 0 => vec![Row {
            id: "TRN-demo-hold-1",
            transacted_days_ago: 1,
            posted_days_ago: 0,
            amount: "-150.00",
            description: "DEMO HOTEL DEPOSIT",
            payee: "Demo Hotel",
            pending: true,
        }],
        Scenario::PostedDropped if day == 0 => vec![posted(
            "TRN-demo-gym-1",
            10,
            "-35.00",
            "DEMO GYM",
            "Demo Gym",
        )],
        Scenario::ManualRowsArrive if day > 0 => vec![
            posted("TRN-demo-check-1", 1, "-120.00", "CHECK 1042", "Check 1042"),
            posted(
                "TRN-demo-sitter-1",
                1,
                "-46.00",
                "DEMO PAY APP *SITTER",
                "Demo Pay App",
            ),
        ],
        Scenario::Drift if day > 0 => vec![posted(
            "TRN-demo-hardware-1",
            1,
            "-45.00",
            "DEMO HARDWARE",
            "Demo Hardware",
        )],
        Scenario::ManualMatchArrives if day > 0 => vec![posted(
            "TRN-demo-tutor-1",
            1,
            "-57.50",
            "DEMO PAY APP *TUTOR",
            "Demo Pay App",
        )],
        _ => Vec::new(),
    }
}

/// The rows the card-payment scenario adds to each account.
struct Moved {
    checking: Vec<Row>,
    card: Row,
    savings: Row,
}

fn transfers(day: u32) -> Moved {
    let paid = Row {
        id: if day == 0 {
            "TRN-demo-cardpay-1"
        } else {
            "TRN-demo-cardpay-2"
        },
        transacted_days_ago: 1,
        posted_days_ago: 0,
        amount: "-229.00",
        description: "DEMO CRCARDPMT",
        payee: "Demo Crcardpmt",
        pending: day == 0,
    };
    Moved {
        checking: vec![
            paid,
            posted(
                "TRN-demo-pocket-1",
                2,
                "-60.00",
                "DEMO POCKET",
                "Demo Pocket",
            ),
            posted(
                "TRN-demo-out-1",
                1,
                "-75.00",
                "ONLINE TRANSFER",
                "Online Transfer",
            ),
        ],
        card: posted(
            "TRN-demo-credit-1",
            2,
            "229.00",
            "PAYMENT THANK YOU",
            "Payment Thank You",
        ),
        savings: posted("TRN-demo-deposit-1", 1, "60.00", "DEPOSIT", "Deposit"),
    }
}

#[allow(clippy::too_many_lines)] // Mostly the rows themselves.
fn accounts(scenario: Scenario, day: u32, currency: &str) -> Vec<Account> {
    let mut checking = vec![
        posted(
            "TRN-demo-pay-1",
            20,
            "2400.00",
            "DEMO EMPLOYER PAYROLL",
            "Demo Employer",
        ),
        posted(
            "TRN-demo-rent-1",
            18,
            "-1200.00",
            "DEMO PROPERTIES RENT",
            "Demo Properties",
        ),
        posted(
            "TRN-demo-groc-1",
            9,
            "-86.12",
            "DEMO GROCER #12",
            "Demo Grocer",
        ),
        posted(
            "TRN-demo-power-1",
            5,
            "-64.30",
            "DEMO POWER CO",
            "Demo Power Co",
        ),
    ];
    checking.extend(scenario_rows(scenario, day));
    let mut card = if scenario == Scenario::MissingData {
        Vec::new()
    } else {
        vec![
            posted(
                "TRN-demo-fuel-1",
                12,
                "-41.25",
                "DEMO FUEL STOP",
                "Demo Fuel Stop",
            ),
            posted("TRN-demo-cafe-1", 3, "-5.75", "DEMO CAFE", "Demo Cafe"),
        ]
    };
    let mut savings = vec![posted(
        "TRN-demo-int-1",
        7,
        "3.18",
        "INTEREST PAID",
        "Demo Credit Union",
    )];

    if scenario == Scenario::CardPayment {
        let moved = transfers(day);
        checking.extend(moved.checking);
        card.push(moved.card);
        savings.push(moved.savings);
    }

    let mut all = vec![
        Account {
            id: "ACT-demo-checking",
            currency: None,
            conn_id: "CON-demo-1",
            name: "Demo Everyday Checking",
            // From day 1 the drift scenario's bank takes $9.50 more than the row it sends (a
            // fee the feed never carries).
            balance: if scenario == Scenario::Drift && day > 0 {
                "1103.08"
            } else {
                "1157.58"
            },
            rows: checking,
        },
        Account {
            id: "ACT-demo-card",
            currency: None,
            conn_id: "CON-demo-1",
            name: "Demo Rewards Card",
            balance: if scenario == Scenario::WrongSign && day > 0 {
                "229.00"
            } else {
                "-229.00"
            },
            rows: card,
        },
        Account {
            id: "ACT-demo-savings",
            currency: None,
            conn_id: "CON-demo-2",
            name: "Demo Savings",
            balance: "5003.18",
            rows: savings,
        },
    ];
    if scenario == Scenario::AccountMissing {
        all.retain(|account| account.id != "ACT-demo-savings");
    }
    if scenario == Scenario::ForeignCurrency {
        all.push(travel(currency));
    }
    all
}

/// The foreign-currency scenario's extra account: a currency other than the fake's own.
fn travel(currency: &str) -> Account {
    Account {
        id: "ACT-demo-travel",
        currency: Some(if currency == "CAD" { "USD" } else { "CAD" }),
        conn_id: "CON-demo-2",
        name: "Demo Travel Card",
        balance: "-80.00",
        rows: vec![posted(
            "TRN-demo-travel-1",
            4,
            "-80.00",
            "DEMO RAIL TICKETS",
            "Demo Rail",
        )],
    }
}

/// The body of `GET /accounts` for `scenario` on `day`, as the query asks for it, with every date
/// counted back from `now` (epoch seconds).
pub fn response(scenario: Scenario, day: u32, query: &Query, currency: &str, now: i64) -> Value {
    let accounts = accounts(scenario, day, currency);
    let errors: Vec<Value> = match scenario {
        Scenario::NeedsAuth => vec![json!({
            "code": "con.auth",
            "msg": "Demo Credit Union needs you to sign in again.",
            "conn_id": "CON-demo-2",
        })],
        Scenario::MissingData => vec![json!({
            "code": "act.missingdata",
            "msg": "Demo Rewards Card: no transactions were available.",
            "conn_id": "CON-demo-1",
            "account_id": "ACT-demo-card",
        })],
        Scenario::GenAuth => vec![json!({
            "code": "gen.auth",
            "msg": "This access URL was disabled. Make a new setup token.",
        })],
        Scenario::ConError => vec![json!({
            "code": "con.failed",
            "msg": "Demo Credit Union is having trouble right now.",
            "conn_id": "CON-demo-2",
        })],
        Scenario::GenApi => vec![json!({
            "code": "gen.api",
            "msg": "Requests asking for more than 90 days of history are slow.",
        })],
        _ => Vec::new(),
    };

    let rendered: Vec<Value> = accounts
        .iter()
        .map(|account| {
            let rows: Vec<Value> = account
                .rows
                .iter()
                .filter(|row| query.version2 && query.pending || !row.pending)
                .filter(|row| {
                    let transacted = now - row.transacted_days_ago * DAY;
                    query.start_date.is_none_or(|start| transacted >= start)
                        && query.end_date.is_none_or(|end| transacted < end)
                })
                .map(|row| row.json(now))
                .collect();
            let age = match scenario {
                Scenario::NeedsAuth if account.conn_id == "CON-demo-2" => 6 * DAY,
                Scenario::StaleData if account.conn_id == "CON-demo-2" => 3 * DAY,
                // The bank refreshes once a day: day 0 two days back, day 1 one, from day 2 now,
                // so each of the first three days is its own snapshot even on a fixed clock.
                Scenario::Drift | Scenario::WrongSign => (2 - i64::from(day.min(2))) * DAY,
                _ => 3600,
            };
            let balance_date = now - age;
            if query.version2 {
                json!({
                    "id": account.id,
                    "conn_id": account.conn_id,
                    "name": account.name,
                    "currency": account.currency.unwrap_or(currency),
                    "balance": account.balance,
                    "available-balance": account.balance,
                    "balance-date": balance_date,
                    "transactions": rows,
                    "holdings": [],
                })
            } else {
                json!({
                    "id": account.id,
                    "org": { "name": "Demo Bank", "sfin-url": "https://bridge.example.test/simplefin" },
                    "name": account.name,
                    "currency": account.currency.unwrap_or(currency),
                    "balance": account.balance,
                    "available-balance": account.balance,
                    "balance-date": balance_date,
                    "transactions": rows,
                })
            }
        })
        .collect();

    if query.version2 {
        json!({
            "errlist": errors,
            "connections": [
                { "conn_id": "CON-demo-1", "name": "First Demo Bank", "org_id": "demo.bank.test", "org_url": "https://demo.bank.test", "sfin_url": "https://bridge.example.test/simplefin" },
                { "conn_id": "CON-demo-2", "name": "Demo Credit Union", "org_id": "demo.cu.test", "org_url": "https://demo.cu.test", "sfin_url": "https://bridge.example.test/simplefin" },
            ],
            "accounts": rendered,
        })
    } else {
        let messages: Vec<Value> = errors
            .iter()
            .filter_map(|e| e.get("msg").cloned())
            .collect();
        json!({ "errors": messages, "accounts": rendered })
    }
}
