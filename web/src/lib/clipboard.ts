// Copyright (c) 2026 the Sarita project authors

/** Copies `text` to the clipboard; the answer says how it went, for a status line. */
export async function copyToClipboard(text: string, what: string): Promise<string> {
  try {
    await navigator.clipboard.writeText(text);
    return `${what} copied`;
  } catch {
    return 'The browser did not allow copying';
  }
}
