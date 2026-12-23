/** The payees whose name holds `search`, ignoring case and spaces at its ends; all if it's empty. */
export function searchPayees<T extends { name: string }>(
  payees: readonly T[],
  search: string,
): T[] {
  const wanted = search.trim().toLocaleLowerCase()
  return payees.filter((payee) => payee.name.toLocaleLowerCase().includes(wanted))
}
