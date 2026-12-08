//! Transaction model, line parser and the Ledger that accumulates balances.

use std::cmp::Ordering;
use std::collections::HashMap;

use crate::js;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Deposit,
    Withdraw,
    Transfer,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Deposit => "deposit",
            Kind::Withdraw => "withdraw",
            Kind::Transfer => "transfer",
        }
    }

    /// `KIND_NAMES.get(name)`
    fn from_name(name: &str) -> Option<Kind> {
        match name {
            "deposit" | "in" | "입금" => Some(Kind::Deposit),
            "withdraw" | "out" | "출금" => Some(Kind::Withdraw),
            "transfer" | "xfer" | "이체" => Some(Kind::Transfer),
            _ => None,
        }
    }
}

/// The account side of a transaction (the TS discriminated union).
#[derive(Debug, Clone)]
pub enum Entry {
    Deposit(String),
    Withdraw(String),
    Transfer { from: String, to: String },
}

#[derive(Debug, Clone)]
pub struct Transaction {
    pub line: usize,
    pub date: String,
    pub amount: i64,
    pub memo: String,
    pub entry: Entry,
}

impl Transaction {
    pub fn accounts(&self) -> Vec<&str> {
        match &self.entry {
            Entry::Deposit(account) | Entry::Withdraw(account) => vec![account.as_str()],
            Entry::Transfer { from, to } => vec![from.as_str(), to.as_str()],
        }
    }

    fn kind(&self) -> Kind {
        match self.entry {
            Entry::Deposit(_) => Kind::Deposit,
            Entry::Withdraw(_) => Kind::Withdraw,
            Entry::Transfer { .. } => Kind::Transfer,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Posting {
    pub date: String,
    pub line: usize,
    pub seq: u8,
    pub account: String,
    pub kind: Kind,
    pub delta: i64,
    pub counterparty: Option<String>,
    pub memo: String,
}

#[derive(Debug)]
pub struct LedgerError(pub String);

impl LedgerError {
    pub fn new(message: String) -> Self {
        LedgerError(message)
    }

    fn at(line: usize, message: &str) -> Self {
        LedgerError(format!("line {line}: {message}"))
    }
}

const MAX_AMOUNT: i64 = 1_000_000_000_000;

fn is_leap_year(year: u32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: u32, month: u32) -> u32 {
    match month {
        2 if is_leap_year(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn digits_value(digits: &str) -> u32 {
    digits.bytes().fold(0, |n, b| n * 10 + u32::from(b - b'0'))
}

/// Matches `/^(\d{4})-(\d{2})-(\d{2})$/` and checks the calendar.
fn parse_date(raw: &str, line: usize) -> Result<String, LedgerError> {
    let invalid = || LedgerError::at(line, &format!("invalid date {}", js::quote(raw)));
    let b = raw.as_bytes();
    let shaped = b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && [0, 1, 2, 3, 5, 6, 8, 9]
            .iter()
            .all(|&i| b[i].is_ascii_digit());
    if !shaped {
        return Err(invalid());
    }
    let (year, month, day) = (
        digits_value(&raw[0..4]),
        digits_value(&raw[5..7]),
        digits_value(&raw[8..10]),
    );
    if !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month) {
        return Err(invalid());
    }
    Ok(raw.to_string())
}

fn parse_amount(raw: &str, line: usize) -> Result<i64, LedgerError> {
    let digits = raw.replace(',', "");
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(LedgerError::at(
            line,
            &format!("invalid amount {}", js::quote(raw)),
        ));
    }
    // Number(digits): leading zeros vanish; more than 13 significant digits is >= 1e13.
    let significant = digits.trim_start_matches('0');
    if significant.is_empty() {
        return Err(LedgerError::at(line, "amount must be positive"));
    }
    let amount = if significant.len() > 13 {
        None
    } else {
        significant.parse::<i64>().ok()
    };
    match amount {
        Some(value) if value <= MAX_AMOUNT => Ok(value),
        _ => Err(LedgerError::at(line, &format!("amount too large: {raw}"))),
    }
}

pub fn parse_line(text: &str, line: usize) -> Result<Option<Transaction>, LedgerError> {
    let content = js::trim(text);
    if content.is_empty() || content.starts_with('#') {
        return Ok(None);
    }
    let fields: Vec<&str> = content.split('|').map(js::trim).collect();
    if fields.len() < 4 || fields.len() > 5 {
        return Err(LedgerError::at(
            line,
            &format!("expected 4 or 5 fields, got {}", fields.len()),
        ));
    }
    let (raw_date, raw_kind, raw_account, raw_amount) =
        (fields[0], fields[1], fields[2], fields[3]);
    let memo = fields.get(4).copied().unwrap_or("");
    let date = parse_date(raw_date, line)?;
    let kind = match Kind::from_name(&raw_kind.to_lowercase()) {
        Some(kind) => kind,
        None => {
            return Err(LedgerError::at(
                line,
                &format!("unknown kind {}", js::quote(raw_kind)),
            ))
        }
    };
    let amount = parse_amount(raw_amount, line)?;
    let entry = if kind == Kind::Transfer {
        let names: Vec<&str> = raw_account.split("->").map(js::trim).collect();
        if names.len() != 2 || names[0].is_empty() || names[1].is_empty() {
            return Err(LedgerError::at(
                line,
                &format!(
                    "transfer needs \"FROM -> TO\", got {}",
                    js::quote(raw_account)
                ),
            ));
        }
        let (from, to) = (names[0], names[1]);
        if from == to {
            return Err(LedgerError::at(
                line,
                &format!("transfer from {from} to itself"),
            ));
        }
        Entry::Transfer {
            from: from.to_string(),
            to: to.to_string(),
        }
    } else {
        if raw_account.is_empty() || raw_account.contains("->") {
            return Err(LedgerError::at(
                line,
                &format!("invalid account {}", js::quote(raw_account)),
            ));
        }
        if kind == Kind::Deposit {
            Entry::Deposit(raw_account.to_string())
        } else {
            Entry::Withdraw(raw_account.to_string())
        }
    };
    Ok(Some(Transaction {
        line,
        date,
        amount,
        memo: memo.to_string(),
        entry,
    }))
}

fn postings_of(tx: &Transaction) -> Vec<Posting> {
    let posting = |seq: u8, account: &str, delta: i64, counterparty: Option<&str>| Posting {
        date: tx.date.clone(),
        line: tx.line,
        seq,
        account: account.to_string(),
        kind: tx.kind(),
        delta,
        counterparty: counterparty.map(str::to_string),
        memo: tx.memo.clone(),
    };
    match &tx.entry {
        Entry::Deposit(account) => vec![posting(0, account.as_str(), tx.amount, None)],
        Entry::Withdraw(account) => vec![posting(0, account.as_str(), -tx.amount, None)],
        Entry::Transfer { from, to } => vec![
            posting(0, from.as_str(), -tx.amount, Some(to.as_str())),
            posting(1, to.as_str(), tx.amount, Some(from.as_str())),
        ],
    }
}

#[derive(Debug, Clone)]
pub struct Account {
    pub name: String,
    pub balance: i64,
    pub count: i64,
    pub last_date: String,
}

impl Account {
    fn new(name: &str) -> Self {
        Account {
            name: name.to_string(),
            balance: 0,
            count: 0,
            last_date: String::new(),
        }
    }

    fn apply(&mut self, posting: &Posting) {
        self.balance += posting.delta;
        self.count += 1;
        if js::cmp16(&posting.date, &self.last_date) == Ordering::Greater {
            self.last_date = posting.date.clone();
        }
    }
}

/// Accounts keep first-seen order like a JS `Map`.
#[derive(Debug, Default)]
pub struct Ledger {
    pub transactions: Vec<Transaction>,
    accounts: Vec<Account>,
    index: HashMap<String, usize>,
    postings: Vec<Posting>,
}

impl Ledger {
    /// `text.split(/\r?\n/)`, line numbers from 1.
    pub fn parse(text: &str) -> Result<Ledger, LedgerError> {
        let mut ledger = Ledger::default();
        for (index, raw) in text.split('\n').enumerate() {
            let raw = raw.strip_suffix('\r').unwrap_or(raw);
            if let Some(tx) = parse_line(raw, index + 1)? {
                ledger.add(tx);
            }
        }
        Ok(ledger)
    }

    pub fn add(&mut self, tx: Transaction) {
        for posting in postings_of(&tx) {
            let i = self.account_index(&posting.account);
            self.accounts[i].apply(&posting);
            self.postings.push(posting);
        }
        self.transactions.push(tx);
    }

    fn account_index(&mut self, name: &str) -> usize {
        if let Some(&i) = self.index.get(name) {
            return i;
        }
        self.accounts.push(Account::new(name));
        self.index.insert(name.to_string(), self.accounts.len() - 1);
        self.accounts.len() - 1
    }

    pub fn accounts(&self) -> &[Account] {
        &self.accounts
    }

    pub fn postings(&self) -> &[Posting] {
        &self.postings
    }
}
