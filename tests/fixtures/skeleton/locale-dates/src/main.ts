// Issue #183: the usual sort by name, thousands separators and a time read
// from text. `node main.ts` prints the report; `node main.ts <when>` adds a
// row, with a time that names its zone, an invalid one, or one that needs
// the local zone.

interface Sale {
  name: string;
  file: string;
  amount: number;
  when: Date;
}

const LINES = [
  "Zoë;part10;1234.5;2024-01-05T10:00:00Z",
  "zoe;part2;1000000;2024-01-05",
  "Ánna;part2;0.125;Fri, 05 Jan 2024 09:00:00 +0900",
  "anna;part1;2.675;2024-01-04T23:30:00-05:00",
  "가나;part03;-1234.5678;someday",
];

function parse(line: string): Sale {
  const [name, file, amount, when] = line.split(";");
  return { name: name!, file: file!, amount: Number(amount), when: new Date(when!) };
}

function byName(a: Sale, b: Sale): number {
  return a.name.localeCompare(b.name) || a.file.localeCompare(b.file, "en", { numeric: true });
}

function money(n: number, digits = 2): string {
  return n.toLocaleString("en-US", { minimumFractionDigits: digits, maximumFractionDigits: digits });
}

function day(when: Date): string {
  return Number.isNaN(when.getTime()) ? "no date" : when.toISOString().slice(0, 16);
}

export function total(sales: Sale[]): string {
  return sales.reduce((sum, sale) => sum + sale.amount, 0).toLocaleString();
}

function main(): void {
  const extra = process.argv.slice(2).map((when) => `extra;part1;1;${when}`);
  const sales = [...LINES, ...extra].map(parse);
  for (const sale of [...sales].sort(byName)) {
    console.log(`${sale.name} ${sale.file} ${money(sale.amount)} ${day(sale.when)}`);
  }
  sales.sort((a, b) => a.file.localeCompare(b.file, undefined, { numeric: true, sensitivity: "base" }));
  console.log(sales.map((sale) => sale.file).join(" "), total(sales));
  console.log(new Intl.NumberFormat("en-US", { maximumFractionDigits: 0 }).format(1234567.5), Date.parse("not a date"));
}

main();
