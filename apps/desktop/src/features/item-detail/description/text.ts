/** The text with every line break written `\n`: what two descriptions are compared as. */
export function normalizeBreaks(text: string): string {
  return text.replace(/\r\n?/g, "\n");
}

/** Whether the text has line breaks and every one of them is `\r\n`. */
export function isCrlfOnly(text: string): boolean {
  return text.includes("\r\n") && !/(?<!\r)\n/.test(text) && !/\r(?!\n)/.test(text);
}
