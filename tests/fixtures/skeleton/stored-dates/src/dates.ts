/** `31/01/2024` as a date in the local time zone. */
export const dayOf = (text: string): Date => {
  const parts = text.split("/").map((part) => parseInt(part));
  return new Date(parts[2]!, parts[1]! - 1, parts[0]!);
};
