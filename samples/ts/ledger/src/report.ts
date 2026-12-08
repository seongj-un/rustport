// Summaries, sorting and the text / JSON renderings of a ledger.

import { LedgerError, accountsOf } from "./ledger.ts";
import type { Account, Ledger, Posting } from "./ledger.ts";
import type { SortKey } from "./cli.ts";

export type AccountSummary = Pick<Account, "name" | "balance" | "count" | "lastDate">;

export interface Summary {
  accounts: AccountSummary[];
  total: number;
  transactions: number;
  period: { from: string; to: string } | null;
  negative: string[];
}

export interface RegisterRow {
  posting: Posting;
  balance: number;
}

type Comparator<T> = (a: T, b: T) => number;

const by =
  <T>(key: (item: T) => string | number, direction: 1 | -1 = 1): Comparator<T> =>
  (a, b) => {
    const ka = key(a);
    const kb = key(b);
    return ka < kb ? -direction : ka > kb ? direction : 0;
  };

const thenBy =
  <T>(...comparators: Comparator<T>[]): Comparator<T> =>
  (a, b) =>
    comparators.reduce((result, compare) => (result !== 0 ? result : compare(a, b)), 0);

const ACCOUNT_ORDER: Record<SortKey, Comparator<Account>> = {
  name: by((a) => a.name),
  balance: thenBy(by((a) => a.balance, -1), by((a) => a.name)),
  count: thenBy(by((a) => a.count, -1), by((a) => a.balance, -1), by((a) => a.name)),
};

const POSTING_ORDER: Comparator<Posting> = thenBy(by((p) => p.date), by((p) => p.line), by((p) => p.seq));

export const formatWon = (n: number): string => String(n).replace(/\B(?=(\d{3})+(?!\d))/g, ",");

const signed = (n: number): string => (n > 0 ? "+" : "") + formatWon(n);

export const toJson = (value: unknown): string => JSON.stringify(value, null, 2) + "\n";

export function buildSummary(ledger: Ledger, sort: SortKey, only: string | null): Summary {
  const accounts = ledger.accounts().filter((a) => only === null || a.name === only);
  if (only !== null && accounts.length === 0) {
    throw new LedgerError(`unknown account ${JSON.stringify(only)}`);
  }
  accounts.sort(ACCOUNT_ORDER[sort]);
  const names = new Set(accounts.map((a) => a.name));
  const involved = ledger.transactions.filter((tx) => accountsOf(tx).some((name) => names.has(name)));
  const dates = involved.map((tx) => tx.date).sort();
  return {
    accounts: accounts.map(({ name, balance, count, lastDate }) => ({ name, balance, count, lastDate })),
    total: accounts.reduce((sum, a) => sum + a.balance, 0),
    transactions: involved.length,
    period: dates.length > 0 ? { from: dates[0], to: dates[dates.length - 1] } : null,
    negative: accounts.filter((a) => a.balance < 0).map((a) => a.name).sort(),
  };
}

export function renderBalances(summary: Summary): string {
  const rows = summary.accounts.map((a) => ({
    name: a.name,
    amount: formatWon(a.balance),
    count: String(a.count),
    flag: a.balance < 0 ? " !" : "",
  }));
  const total = formatWon(summary.total);
  const nameWidth = Math.max("ACCOUNT".length, ...rows.map((r) => r.name.length));
  const amountWidth = Math.max("BALANCE".length, total.length, ...rows.map((r) => r.amount.length));
  const line = (name: string, amount: string, count: string): string =>
    `${name.padEnd(nameWidth)}  ${amount.padStart(amountWidth)}  ${count.padStart(4)}`;
  const period = summary.period === null ? "(empty)" : `${summary.period.from} ~ ${summary.period.to}`;
  return [
    `period: ${period}`,
    line("ACCOUNT", "BALANCE", "TXNS"),
    ...rows.map((r) => line(r.name, r.amount, r.count) + r.flag),
    "-".repeat(nameWidth + amountWidth + 8),
    line("TOTAL", total, String(summary.transactions)),
  ].join("\n") + "\n";
}

export function registerRows(ledger: Ledger, only: string | null): RegisterRow[] {
  const running = new Map<string, number>();
  return [...ledger.postings()]
    .sort(POSTING_ORDER)
    .map((posting) => {
      const balance = (running.get(posting.account) ?? 0) + posting.delta;
      running.set(posting.account, balance);
      return { posting, balance };
    })
    .filter((row) => only === null || row.posting.account === only);
}

export function renderRegister(rows: RegisterRow[]): string {
  if (rows.length === 0) return "(no postings)\n";
  const cells = rows.map(({ posting: p, balance }) => ({
    date: p.date,
    kind: p.kind as string,
    account: p.account,
    amount: signed(p.delta),
    balance: formatWon(balance),
    note: [p.counterparty && `(${p.delta < 0 ? "→" : "←"} ${p.counterparty})`, p.memo].filter(Boolean).join(" "),
  }));
  type Cells = (typeof cells)[number];
  const width = (key: keyof Cells, title: string): number =>
    Math.max(title.length, ...cells.map((c) => c[key].length));
  const widths = { account: width("account", "ACCOUNT"), amount: width("amount", "AMOUNT"), balance: width("balance", "BALANCE") };
  const header: Cells = { date: "DATE", kind: "KIND", account: "ACCOUNT", amount: "AMOUNT", balance: "BALANCE", note: "MEMO" };
  const line = (c: Cells): string =>
    [
      c.date.padEnd(10),
      c.kind.padEnd(8),
      c.account.padEnd(widths.account),
      c.amount.padStart(widths.amount),
      c.balance.padStart(widths.balance),
      c.note,
    ].join("  ").trimEnd();
  return [header, ...cells].map(line).join("\n") + "\n";
}

export const registerEntry = ({ posting: p, balance }: RegisterRow) => ({
  date: p.date,
  line: p.line,
  account: p.account,
  kind: p.kind,
  amount: p.delta,
  balance,
  counterparty: p.counterparty,
  memo: p.memo || undefined,
});
