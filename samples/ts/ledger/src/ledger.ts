// Transaction model, line parser and the Ledger that accumulates balances.

export type Kind = "deposit" | "withdraw" | "transfer";

type TxBase = { line: number; date: string; amount: number; memo: string };

export type Transaction =
  | (TxBase & { kind: "deposit" | "withdraw"; account: string })
  | (TxBase & { kind: "transfer"; from: string; to: string });

export interface Posting {
  date: string;
  line: number;
  seq: number;
  account: string;
  kind: Kind;
  delta: number;
  counterparty?: string;
  memo: string;
}

export class LedgerError extends Error {
  constructor(message: string, line?: number) {
    super(line === undefined ? message : `line ${line}: ${message}`);
    this.name = "LedgerError";
  }
}

const KIND_NAMES = new Map<string, Kind>([
  ["deposit", "deposit"], ["in", "deposit"], ["입금", "deposit"],
  ["withdraw", "withdraw"], ["out", "withdraw"], ["출금", "withdraw"],
  ["transfer", "transfer"], ["xfer", "transfer"], ["이체", "transfer"],
]);

const DATE_PATTERN = /^(\d{4})-(\d{2})-(\d{2})$/;
const MAX_AMOUNT = 1_000_000_000_000;

const isLeapYear = (year: number): boolean => (year % 4 === 0 && year % 100 !== 0) || year % 400 === 0;

function daysInMonth(year: number, month: number): number {
  if (month === 2) return isLeapYear(year) ? 29 : 28;
  return [4, 6, 9, 11].includes(month) ? 30 : 31;
}

function parseDate(raw: string, line: number): string {
  const match = DATE_PATTERN.exec(raw);
  if (match === null) throw new LedgerError(`invalid date ${JSON.stringify(raw)}`, line);
  const [year, month, day] = match.slice(1).map(Number);
  if (month < 1 || month > 12 || day < 1 || day > daysInMonth(year, month)) {
    throw new LedgerError(`invalid date ${JSON.stringify(raw)}`, line);
  }
  return raw;
}

function parseAmount(raw: string, line: number): number {
  const digits = raw.replaceAll(",", "");
  if (!/^\d+$/.test(digits)) throw new LedgerError(`invalid amount ${JSON.stringify(raw)}`, line);
  const amount = Number(digits);
  if (amount === 0) throw new LedgerError("amount must be positive", line);
  if (amount > MAX_AMOUNT) throw new LedgerError(`amount too large: ${raw}`, line);
  return amount;
}

export function parseLine(text: string, line: number): Transaction | null {
  const content = text.trim();
  if (content === "" || content.startsWith("#")) return null;
  const fields = content.split("|").map((field) => field.trim());
  if (fields.length < 4 || fields.length > 5) {
    throw new LedgerError(`expected 4 or 5 fields, got ${fields.length}`, line);
  }
  const [rawDate, rawKind, rawAccount, rawAmount, memo = ""] = fields;
  const date = parseDate(rawDate, line);
  const kind = KIND_NAMES.get(rawKind.toLowerCase());
  if (kind === undefined) throw new LedgerError(`unknown kind ${JSON.stringify(rawKind)}`, line);
  const amount = parseAmount(rawAmount, line);
  if (kind === "transfer") {
    const [from, to, ...rest] = rawAccount.split("->").map((name) => name.trim());
    if (to === undefined || rest.length > 0 || from === "" || to === "") {
      throw new LedgerError(`transfer needs "FROM -> TO", got ${JSON.stringify(rawAccount)}`, line);
    }
    if (from === to) throw new LedgerError(`transfer from ${from} to itself`, line);
    return { line, date, kind, from, to, amount, memo };
  }
  if (rawAccount === "" || rawAccount.includes("->")) {
    throw new LedgerError(`invalid account ${JSON.stringify(rawAccount)}`, line);
  }
  return { line, date, kind, account: rawAccount, amount, memo };
}

export const accountsOf = (tx: Transaction): string[] =>
  tx.kind === "transfer" ? [tx.from, tx.to] : [tx.account];

function* postingsOf(tx: Transaction): Generator<Posting> {
  const base = { date: tx.date, line: tx.line, kind: tx.kind, memo: tx.memo };
  switch (tx.kind) {
    case "deposit":
      yield { ...base, seq: 0, account: tx.account, delta: tx.amount };
      break;
    case "withdraw":
      yield { ...base, seq: 0, account: tx.account, delta: -tx.amount };
      break;
    case "transfer":
      yield { ...base, seq: 0, account: tx.from, delta: -tx.amount, counterparty: tx.to };
      yield { ...base, seq: 1, account: tx.to, delta: tx.amount, counterparty: tx.from };
      break;
  }
}

export class Account {
  readonly name: string;
  balance = 0;
  count = 0;
  lastDate = "";

  constructor(name: string) {
    this.name = name;
  }

  apply(posting: Posting): void {
    this.balance += posting.delta;
    this.count += 1;
    if (posting.date > this.lastDate) this.lastDate = posting.date;
  }
}

export class Ledger {
  readonly transactions: Transaction[] = [];
  readonly #accounts = new Map<string, Account>();
  readonly #postings: Posting[] = [];

  static parse(text: string): Ledger {
    const ledger = new Ledger();
    text.split(/\r?\n/).forEach((raw, index) => {
      const tx = parseLine(raw, index + 1);
      if (tx !== null) ledger.add(tx);
    });
    return ledger;
  }

  add(tx: Transaction): void {
    this.transactions.push(tx);
    for (const posting of postingsOf(tx)) {
      this.#postings.push(posting);
      this.#account(posting.account).apply(posting);
    }
  }

  #account(name: string): Account {
    let account = this.#accounts.get(name);
    if (account === undefined) {
      account = new Account(name);
      this.#accounts.set(name, account);
    }
    return account;
  }

  accounts(): Account[] {
    return [...this.#accounts.values()];
  }

  postings(): readonly Posting[] {
    return this.#postings;
  }
}
