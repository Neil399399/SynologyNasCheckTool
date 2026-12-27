import { Address } from "@/types/backup";

/** The columns of the batch table, in the order they are pasted from a spreadsheet. */
export const BATCH_COLUMNS = [
  "company",
  "location",
  "address",
  "user",
  "password",
] as const;

export type BatchColumn = (typeof BATCH_COLUMNS)[number];
export type BatchRow = Record<BatchColumn, string>;

export const emptyRow = (): BatchRow => ({
  company: "",
  location: "",
  address: "",
  user: "",
  password: "",
});

export const isEmpty = (row: BatchRow) =>
  BATCH_COLUMNS.every((column) => row[column].trim() === "");

/**
 * An IP or host name has a dot or colon, a QuickConnect ID has neither.
 * QuickConnect links are recognized by their domain.
 */
export function addressType(address: string): Address["type"] {
  if (/quickconnect\.(to|cn)/i.test(address)) return "quickconnect";

  return /[.:]/.test(address) ? "lan" : "quickconnect";
}

const isHeader = (cells: string[]) =>
  cells.some((cell) => /^(password|密碼)$/i.test(cell.trim()));

/** Splits cells copied from a spreadsheet: tabs between columns, one line per row. */
export function parseCells(text: string): string[][] {
  const rows = text
    .replace(/\r\n?/g, "\n")
    .replace(/\n+$/, "")
    .split("\n")
    .map((line) => line.split("\t"));

  return rows.length > 1 && isHeader(rows[0]) ? rows.slice(1) : rows;
}

/** Writes `cells` into the table, with its top left corner at the given cell. */
export function pasteCells(
  rows: BatchRow[],
  cells: string[][],
  top: number,
  left: number,
): BatchRow[] {
  const result = rows.map((row) => ({ ...row }));

  cells.forEach((line, y) => {
    const row = (result[top + y] ??= emptyRow());

    line.slice(0, BATCH_COLUMNS.length - left).forEach((cell, x) => {
      const column = BATCH_COLUMNS[left + x];

      // Spaces can be part of a password.
      row[column] = column === "password" ? cell : cell.trim();
    });
  });

  return result;
}
