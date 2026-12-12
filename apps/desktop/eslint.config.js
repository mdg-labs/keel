import js from "@eslint/js";
import reactHooks from "eslint-plugin-react-hooks";
import globals from "globals";
import tseslint from "typescript-eslint";

export default tseslint.config(
  // bindings.gen.ts is generator output (scripts/check-bindings.sh); tsc still typechecks it.
  { ignores: ["dist", "src-tauri", "src/lib/bindings.gen.ts"] },
  js.configs.recommended,
  ...tseslint.configs.recommended,
  reactHooks.configs.flat.recommended,
  {
    files: ["src/**/*.{ts,tsx}"],
    languageOptions: { globals: globals.browser },
  },
  {
    // Every call to the core goes through lib/core.ts (ADR-0008); only it and the generated
    // bindings may reach the Tauri invoke API.
    files: ["src/**/*.{ts,tsx}"],
    ignores: ["src/lib/core.ts", "src/lib/bindings.gen.ts"],
    rules: {
      "no-restricted-imports": [
        "error",
        {
          paths: [
            {
              name: "@tauri-apps/api/core",
              message: "Call the core through src/lib/core.ts and its hooks (src/lib/use-core.ts).",
            },
          ],
        },
      ],
    },
  },
  {
    files: ["*.ts", "*.js"],
    languageOptions: { globals: globals.node },
  },
);
