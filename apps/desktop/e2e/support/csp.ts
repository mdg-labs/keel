// The content security policy of the window (`app.security.csp` in tauri.conf.json) is checked by
// the run itself. The webview keeps the violations of a document from its start, so they are read
// before the run leaves a document (a reload, the end of the app), and one of them fails the spec.

const READ = String.raw`
return new Promise((resolve) => {
  const violations = [];
  const note = (reports) => {
    for (const { body } of reports) {
      violations.push({
        directive: body.effectiveDirective,
        blocked: body.blockedURL,
        source: body.sourceFile,
        line: body.lineNumber,
      });
    }
  };
  const observer = new ReportingObserver(note, { types: ["csp-violation"], buffered: true });
  observer.observe();
  // The reports kept from before the observer arrive in a task of their own.
  setTimeout(() => {
    note(observer.takeRecords());
    observer.disconnect();
    resolve(violations);
  }, 200);
});
`;

export type Violation = {
  directive: string;
  blocked: string | null;
  source: string | null;
  line: number | null;
};

/** The violations of the policy that the current document has reported since it was loaded. */
export async function cspViolations(browser: WebdriverIO.Browser): Promise<Violation[]> {
  return (await browser.execute(READ)) as unknown as Violation[];
}

/** Fails when the current document has violated the policy, or when that cannot be read. */
export async function expectNoCspViolations(browser: WebdriverIO.Browser): Promise<void> {
  const violations = await cspViolations(browser);
  if (violations.length > 0) {
    throw new Error(`the content security policy was violated: ${JSON.stringify(violations, null, 2)}`);
  }
}
