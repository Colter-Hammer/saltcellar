// What this device remembers, in localStorage. Private browsing can refuse storage: a choice then
// lasts only as long as the page holds it.

export function read(key: string): string | null {
  try {
    return localStorage.getItem(key)
  } catch {
    return null
  }
}

export function write(key: string, value: string): void {
  try {
    localStorage.setItem(key, value)
  } catch {
    // Refused: see above.
  }
}
