//! Summaries, sorting and the text / JSON renderings of a ledger.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use crate::cli::SortKey;
use crate::js::{self, Json};
use crate::ledger::{Account, Ledger, LedgerError, Posting};

pub struct AccountSummary {
    pub name: String,
    pub balance: i64,
    pub count: i64,
    pub last_date: String,
}

pub struct Summary {
    pub accounts: Vec<AccountSummary>,
    pub total: i64,
    pub transactions: usize,
    pub period: Option<(String, String)>,
    pub negative: Vec<String>,
}

pub struct RegisterRow<'a> {
    pub posting: &'a Posting,
    pub balance: i64,
}

/// `ACCOUNT_ORDER[sort]`: descending keys first, name ascending breaks ties.
fn account_order(sort: SortKey, a: &Account, b: &Account) -> Ordering {
    let by_name = || js::cmp16(&a.name, &b.name);
    match sort {
        SortKey::Name => by_name(),
        SortKey::Balance => b.balance.cmp(&a.balance).then_with(by_name),
        SortKey::Count => b
            .count
            .cmp(&a.count)
            .then_with(|| b.balance.cmp(&a.balance))
            .then_with(by_name),
    }
}

/// `POSTING_ORDER`: date, then source line, then posting within the line.
fn posting_order(a: &Posting, b: &Posting) -> Ordering {
    js::cmp16(&a.date, &b.date)
        .then(a.line.cmp(&b.line))
        .then(a.seq.cmp(&b.seq))
}

/// `String(n).replace(/\B(?=(\d{3})+(?!\d))/g, ",")`
pub fn format_won(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + 1);
    if n < 0 {
        out.push('-');
    }
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn signed(n: i64) -> String {
    let sign = if n > 0 { "+" } else { "" };
    format!("{sign}{}", format_won(n))
}

pub fn to_json(value: &Json) -> String {
    value.pretty() + "\n"
}

pub fn build_summary(
    ledger: &Ledger,
    sort: SortKey,
    only: Option<&str>,
) -> Result<Summary, LedgerError> {
    let mut accounts: Vec<&Account> = ledger
        .accounts()
        .iter()
        .filter(|a| only.map_or(true, |name| a.name == name))
        .collect();
    if let (Some(name), true) = (only, accounts.is_empty()) {
        return Err(LedgerError::new(format!(
            "unknown account {}",
            js::quote(name)
        )));
    }
    accounts.sort_by(|a, b| account_order(sort, a, b));
    let names: HashSet<&str> = accounts.iter().map(|a| a.name.as_str()).collect();
    let involved: Vec<_> = ledger
        .transactions
        .iter()
        .filter(|tx| tx.accounts().iter().any(|name| names.contains(name)))
        .collect();
    let mut dates: Vec<&str> = involved.iter().map(|tx| tx.date.as_str()).collect();
    dates.sort_by(|a, b| js::cmp16(a, b));
    let mut negative: Vec<String> = accounts
        .iter()
        .filter(|a| a.balance < 0)
        .map(|a| a.name.clone())
        .collect();
    negative.sort_by(|a, b| js::cmp16(a, b));
    Ok(Summary {
        accounts: accounts
            .iter()
            .map(|a| AccountSummary {
                name: a.name.clone(),
                balance: a.balance,
                count: a.count,
                last_date: a.last_date.clone(),
            })
            .collect(),
        total: accounts.iter().map(|a| a.balance).sum(),
        transactions: involved.len(),
        period: match (dates.first(), dates.last()) {
            (Some(from), Some(to)) => Some((from.to_string(), to.to_string())),
            _ => None,
        },
        negative,
    })
}

impl Summary {
    pub fn to_json(&self) -> Json {
        let accounts = self
            .accounts
            .iter()
            .map(|a| {
                Json::Obj(vec![
                    ("name", Json::Str(a.name.clone())),
                    ("balance", Json::Num(a.balance)),
                    ("count", Json::Num(a.count)),
                    ("lastDate", Json::Str(a.last_date.clone())),
                ])
            })
            .collect();
        let period = match &self.period {
            None => Json::Null,
            Some((from, to)) => Json::Obj(vec![
                ("from", Json::Str(from.clone())),
                ("to", Json::Str(to.clone())),
            ]),
        };
        Json::Obj(vec![
            ("accounts", Json::Arr(accounts)),
            ("total", Json::Num(self.total)),
            ("transactions", Json::Num(self.transactions as i64)),
            ("period", period),
            (
                "negative",
                Json::Arr(self.negative.iter().map(|n| Json::Str(n.clone())).collect()),
            ),
        ])
    }
}

pub fn render_balances(summary: &Summary) -> String {
    struct Row<'a> {
        name: &'a str,
        amount: String,
        count: String,
        flag: &'static str,
    }
    let rows: Vec<Row> = summary
        .accounts
        .iter()
        .map(|a| Row {
            name: &a.name,
            amount: format_won(a.balance),
            count: a.count.to_string(),
            flag: if a.balance < 0 { " !" } else { "" },
        })
        .collect();
    let total = format_won(summary.total);
    let name_width = rows
        .iter()
        .map(|r| js::len16(r.name))
        .fold(js::len16("ACCOUNT"), usize::max);
    let amount_width = rows
        .iter()
        .map(|r| js::len16(&r.amount))
        .fold(js::len16("BALANCE").max(js::len16(&total)), usize::max);
    let line = |name: &str, amount: &str, count: &str| {
        format!(
            "{}  {}  {}",
            js::pad_end(name, name_width),
            js::pad_start(amount, amount_width),
            js::pad_start(count, 4)
        )
    };
    let period = match &summary.period {
        None => "(empty)".to_string(),
        Some((from, to)) => format!("{from} ~ {to}"),
    };
    let mut lines = vec![
        format!("period: {period}"),
        line("ACCOUNT", "BALANCE", "TXNS"),
    ];
    lines.extend(
        rows.iter()
            .map(|r| line(r.name, &r.amount, &r.count) + r.flag),
    );
    lines.push("-".repeat(name_width + amount_width + 8));
    lines.push(line("TOTAL", &total, &summary.transactions.to_string()));
    lines.join("\n") + "\n"
}

pub fn register_rows<'a>(ledger: &'a Ledger, only: Option<&str>) -> Vec<RegisterRow<'a>> {
    let mut postings: Vec<&Posting> = ledger.postings().iter().collect();
    postings.sort_by(|a, b| posting_order(a, b));
    let mut running: HashMap<&str, i64> = HashMap::new();
    postings
        .into_iter()
        .map(|posting| {
            let balance =
                running.get(posting.account.as_str()).copied().unwrap_or(0) + posting.delta;
            running.insert(&posting.account, balance);
            RegisterRow { posting, balance }
        })
        .filter(|row| only.map_or(true, |name| row.posting.account == name))
        .collect()
}

struct Cells {
    date: String,
    kind: String,
    account: String,
    amount: String,
    balance: String,
    note: String,
}

pub fn render_register(rows: &[RegisterRow]) -> String {
    if rows.is_empty() {
        return "(no postings)\n".to_string();
    }
    let cells: Vec<Cells> = rows
        .iter()
        .map(|row| {
            let p = row.posting;
            let arrow = if p.delta < 0 { "→" } else { "←" };
            let party = p
                .counterparty
                .as_ref()
                .map(|cp| format!("({arrow} {cp})"))
                .unwrap_or_default();
            let note: Vec<&str> = [party.as_str(), p.memo.as_str()]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect();
            Cells {
                date: p.date.clone(),
                kind: p.kind.as_str().to_string(),
                account: p.account.clone(),
                amount: signed(p.delta),
                balance: format_won(row.balance),
                note: note.join(" "),
            }
        })
        .collect();
    let account_width = cells
        .iter()
        .map(|c| js::len16(&c.account))
        .fold(js::len16("ACCOUNT"), usize::max);
    let amount_width = cells
        .iter()
        .map(|c| js::len16(&c.amount))
        .fold(js::len16("AMOUNT"), usize::max);
    let balance_width = cells
        .iter()
        .map(|c| js::len16(&c.balance))
        .fold(js::len16("BALANCE"), usize::max);
    let header = Cells {
        date: "DATE".to_string(),
        kind: "KIND".to_string(),
        account: "ACCOUNT".to_string(),
        amount: "AMOUNT".to_string(),
        balance: "BALANCE".to_string(),
        note: "MEMO".to_string(),
    };
    let line = |c: &Cells| {
        let joined = [
            js::pad_end(&c.date, 10),
            js::pad_end(&c.kind, 8),
            js::pad_end(&c.account, account_width),
            js::pad_start(&c.amount, amount_width),
            js::pad_start(&c.balance, balance_width),
            c.note.clone(),
        ]
        .join("  ");
        js::trim_end(&joined).to_string()
    };
    let lines: Vec<String> = std::iter::once(&header)
        .chain(cells.iter())
        .map(line)
        .collect();
    lines.join("\n") + "\n"
}

/// `registerEntry`: `counterparty` and an empty `memo` are `undefined`, so omitted.
pub fn register_entry(row: &RegisterRow) -> Json {
    let p = row.posting;
    let mut fields = vec![
        ("date", Json::Str(p.date.clone())),
        ("line", Json::Num(p.line as i64)),
        ("account", Json::Str(p.account.clone())),
        ("kind", Json::Str(p.kind.as_str().to_string())),
        ("amount", Json::Num(p.delta)),
        ("balance", Json::Num(row.balance)),
    ];
    if let Some(cp) = &p.counterparty {
        fields.push(("counterparty", Json::Str(cp.clone())));
    }
    if !p.memo.is_empty() {
        fields.push(("memo", Json::Str(p.memo.clone())));
    }
    Json::Obj(fields)
}
